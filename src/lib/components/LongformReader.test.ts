import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
vi.mock("svelte", () => vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"));
vi.mock("svelte/internal/init-operations", () => vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
import { invoke } from "@tauri-apps/api/core";
import LongformReader from "./LongformReader.svelte";

const ipc = vi.mocked(invoke);
const sha = "a".repeat(64);
const header = {session:"1:"+sha,sha256:sha,bytes:112,title:"Fictional preview",creators:["Test writer"],language:"en",identifier:null,rights_statement:null,
  chapters:[{heading:"First",linear:true,blocks:2,art:1},{heading:"Second",linear:true,blocks:1,art:0}]};
const png = "data:image/png;base64,iVBORw0KGgo=";
const emptyShelf={books:[],used_bytes:0,max_bytes:536870912,max_books:32,pending_count:0};
let host:HTMLElement; let app:ReturnType<typeof mount> | undefined;
function click(label:string) {
  const button = Array.from(host.querySelectorAll("button")).find(b=>b.textContent?.trim()===label);
  if (!button) throw new Error("Missing button: "+label);
  button.click(); flushSync();
}
beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype,"scrollIntoView",{configurable:true,value:vi.fn()});
  vi.stubGlobal("IntersectionObserver",undefined);
  host=document.createElement("div");document.body.append(host);
});
afterEach(async () => {
  if(app) await unmount(app); app=undefined;
  host.remove();vi.unstubAllGlobals();vi.clearAllMocks();
});
describe("ephemeral longform reader",()=>{
  it("reads typed chunks, renders real local raster response, navigates and closes",async()=>{
    ipc.mockImplementation(async (command, args) => {
      if(command==="list_longform_library") return emptyShelf as never;
      if(command==="open_longform_preview") return header as never;
      if(command==="longform_chapter"){
        const {index,start}=args as {index:number;start:number};
        return (index===0?{
          index,start,next:start===0?1:null,total_blocks:2,heading:"First",
          text_blocks:[start===0?"<script>literal text</script>":"Continued"],art:start===0?[{resource_id:0,after_text_blocks:1,alt:"Exact art",internal_name:"original.png"}]:[],stripped_external_links:1
        }:{index,start,next:null,total_blocks:1,heading:"Second",text_blocks:["Second chapter"],art:[],stripped_external_links:0}) as never;
      }
      if(command==="longform_art") return {data_uri:png,width:2,height:3,source_width:2,source_height:3,source_sha256:"b".repeat(64),edition_sha256:sha} as never;
      if(command==="close_longform_preview") return undefined as never;
      throw new Error("Unexpected command");
    });
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    click("Choose local EPUB");
    await vi.waitFor(()=>expect(host.textContent).toContain("literal text"));
    expect(host.querySelector("img")).toBeNull();
    click("View original artwork - Exact art");
    await vi.waitFor(()=>expect(host.querySelector("img")?.getAttribute("src")).toBe(png));
    const art=host.querySelector("img")!;
    expect(art.closest(".lf-art-preview")).not.toBeNull();
    expect(host.querySelector(".lf-screen-flow")?.contains(art)).toBe(false);
    const flow=host.querySelector<HTMLElement>(".lf-screen-flow")!;
    // Svelte sets the boolean DOM property in jsdom; in a browser it also reflects the attribute.
    expect(flow.inert || flow.hasAttribute("inert")).toBe(true);
    expect(flow.getAttribute("aria-hidden")).toBe("true");
    expect(host.querySelector(".screen-nav")?.contains(art)).toBe(false);
    expect(host.querySelector("script")).toBeNull();
    expect(ipc).toHaveBeenCalledWith("longform_art",{session:header.session,chapter:0,resourceId:0});
    expect(host.textContent).toContain("no link is active");
    click("Hide original artwork - Exact art");
    await vi.waitFor(()=>expect(host.querySelector("img")).toBeNull());
    expect(!!flow.inert || flow.hasAttribute("inert")).toBe(false);
    expect(flow.getAttribute("aria-hidden")).toBeNull();
    click("More text");
    await vi.waitFor(()=>expect(host.textContent).toContain("Continued"));
    click("Earlier text");
    await vi.waitFor(()=>expect(host.textContent).toContain("literal text"));
    const select=host.querySelector("select")!;
    select.value="1";select.dispatchEvent(new Event("change",{bubbles:true}));flushSync();
    await vi.waitFor(()=>expect(host.textContent).toContain("Second chapter"));
    expect(ipc).toHaveBeenCalledWith("longform_chapter",{session:header.session,index:1,start:0}); if(app){await unmount(app);app=undefined;} expect(ipc).toHaveBeenCalledWith("close_longform_preview", {owner:expect.any(String)});
  });
  it("native picker cancel leaves reader empty and does not request a chapter",async()=>{
    ipc.mockResolvedValue(null as never);
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    click("Choose local EPUB");
    await vi.waitFor(()=>expect((host.querySelectorAll("button")[1] as HTMLButtonElement).disabled).toBe(false));
    expect(host.textContent).toContain("Read an EPUB");
    expect(ipc.mock.calls.some(c=>c[0]==="longform_chapter")).toBe(false);
  });
  it("keeps only one selected raster and scopes a stale reader close",async()=>{
    let resolveFirst:(v:unknown)=>void=()=>{};
    let firstOwner="";
    const markers=[{resource_id:0,after_text_blocks:0,alt:"A",internal_name:"a.png"},{resource_id:1,after_text_blocks:1,alt:"B",internal_name:"b.png"}];
    const image={data_uri:png,width:2,height:3,source_width:2,source_height:3,source_sha256:"b".repeat(64),edition_sha256:sha};
    ipc.mockImplementation(async(command,args)=>{
      if(command==="list_longform_library")return emptyShelf as never;
      if(command==="open_longform_preview"){
        firstOwner=(args as {owner:string}).owner; return header as never;
      }
      if(command==="longform_chapter")return {index:0,start:0,next:null,total_blocks:1,heading:"First",text_blocks:["Body"],art:markers,stripped_external_links:0} as never;
      if(command==="longform_art"){
        if((args as {resourceId:number}).resourceId===0)return await new Promise<unknown>(r=>{resolveFirst=r}) as never;
        return image as never;
      }
      return undefined as never;
    });
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    click("Choose local EPUB");
    await vi.waitFor(()=>expect(host.textContent).toContain("View original artwork - A"));
    click("View original artwork - A");
    await vi.waitFor(()=>expect(ipc).toHaveBeenCalledWith("longform_art",{session:header.session,chapter:0,resourceId:0}));
    click("View original artwork - B");resolveFirst(image);
    await vi.waitFor(()=>expect(host.querySelectorAll("img").length).toBe(1));
    expect(host.querySelector("img")?.alt).toBe("B");
    const oldOwner=firstOwner;
    if(app){await unmount(app);app=undefined;}
    expect(ipc).toHaveBeenCalledWith("close_longform_preview",{owner:oldOwner});
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    click("Choose local EPUB");
    await vi.waitFor(()=>expect(firstOwner).not.toBe(oldOwner));
  });
  it("explicitly saves the current original and reopens by stored digest after remount",async()=>{
    let saved=false;
    const book={sha256:sha,bytes:112,title:"Fictional preview",creators:["Test writer"],language:"en",identifier:null,rights_statement:null,age_suggestion:null};
    ipc.mockImplementation(async(command,args)=>{
      if(command==="list_longform_library")return (saved?{...emptyShelf,books:[book],used_bytes:112}:emptyShelf) as never;
      if(command==="open_longform_preview"||command==="open_longform_library")return header as never;
      if(command==="longform_chapter")return {index:0,start:0,next:null,total_blocks:1,heading:"First",text_blocks:["Original text"],art:[],stripped_external_links:0} as never;
      if(command==="add_longform_library"){
        const a=args as {owner:string;session:string};expect(a.session).toBe(header.session);expect(a.owner).toMatch(/^[a-f0-9-]{36}$/);
        saved=true;return {sha256:sha,duplicate:false} as never;
      }
      return undefined as never;
    });
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    await vi.waitFor(()=>expect(host.textContent).toContain("No saved editions yet"));
    expect(ipc.mock.calls.some(c=>c[0]==="add_longform_library")).toBe(false);
    click("Choose local EPUB");
    await vi.waitFor(()=>expect(host.textContent).toContain("Original text"));
    expect(ipc.mock.calls.some(c=>c[0]==="add_longform_library")).toBe(false);
    click("Add to local library");
    await vi.waitFor(()=>expect(host.textContent).toContain("Saved in local library"));
    expect(ipc.mock.calls.filter(c=>c[0]==="add_longform_library")).toHaveLength(1);
    if(app){await unmount(app);app=undefined;}
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    await vi.waitFor(()=>expect(host.textContent).toContain("Open saved edition"));
    expect(host.textContent).toContain("stored source metadata, not a fresh verification");
    click("Open saved edition");
    await vi.waitFor(()=>expect(host.textContent).toContain("Original text"));
    expect(ipc).toHaveBeenCalledWith("open_longform_library",{owner:expect.any(String),id:sha});
    expect(ipc.mock.calls.filter(c=>c[0]==="add_longform_library")).toHaveLength(1);
  });
  it("bounds saved edition landing and reaches all six with explicit pages",async()=>{
    const books=Array.from({length:6},(_,i)=>({sha256:String(i).repeat(64),bytes:112,title:"Saved "+(i+1),creators:["Writer"],language:"en",identifier:null,rights_statement:null,age_suggestion:null}));
    ipc.mockImplementation(async command=>command==="list_longform_library"?{...emptyShelf,books,used_bytes:672} as never:undefined as never);
    app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
    await vi.waitFor(()=>expect(host.querySelectorAll(".saved-edition").length).toBeGreaterThan(0));
    const originalWidth=window.innerWidth,originalHeight=window.innerHeight;
    Object.defineProperties(window,{innerWidth:{configurable:true,value:1103},innerHeight:{configurable:true,value:651}});
    window.dispatchEvent(new Event("resize"));flushSync();
    const seen=new Set<string>();
    const read=()=>{const rows=Array.from(host.querySelectorAll(".saved-edition"));expect(rows.length).toBeLessThanOrEqual(3);rows.forEach(r=>seen.add(r.querySelector("h3")!.textContent!));};
    read();const next=()=>host.querySelector<HTMLButtonElement>('[aria-label="Next saved editions page"]')!;
    expect(next()).not.toBeNull();
    while(!next().disabled){next().click();flushSync();read();}
    expect(seen.size).toBe(6);expect(host.querySelector<HTMLButtonElement>('[aria-label="Previous saved editions page"]')!.disabled).toBe(false);
    Object.defineProperties(window,{innerWidth:{configurable:true,value:1280},innerHeight:{configurable:true,value:672}});
    window.dispatchEvent(new Event("resize"));flushSync();read();
    Object.defineProperties(window,{innerWidth:{configurable:true,value:originalWidth},innerHeight:{configurable:true,value:originalHeight}});
  });
});


it("pages a long original chapter without truncating its text or moving chapter controls",async()=>{
  const text=Array.from({length:140},(_,i)=>"Original paragraph "+i);
  ipc.mockImplementation(async(command)=>{
    if(command==="list_longform_library")return emptyShelf as never;
    if(command==="open_longform_preview")return header as never;
    if(command==="longform_chapter")return {index:0,start:0,next:null,total_blocks:140,heading:"First",text_blocks:text,art:[],stripped_external_links:0} as never;
    return undefined as never;
  });
  app=mount(LongformReader,{target:host,props:{onBack:vi.fn()}});
  click("Choose local EPUB");
  await vi.waitFor(()=>expect(host.querySelectorAll(".chapter-text").length).toBe(140));
  const flow=host.querySelector(".lf-screen-flow") as HTMLDivElement;
  Object.defineProperties(flow,{clientWidth:{configurable:true,value:300},scrollWidth:{configurable:true,value:1272}});
  flow.dispatchEvent(new Event("scroll"));flushSync();
  click("Next screen");
  expect(flow.scrollLeft).toBe(324);
  expect(host.querySelector(".screen-nav")?.textContent).toContain("Screen 2 / 4");
  expect(host.querySelectorAll(".chapter-text").length).toBe(140);
  expect(host.querySelector(".chapter-text:last-of-type")?.textContent).toBe("Original paragraph 139");
  expect(flow.contains(host.querySelector(".screen-nav"))).toBe(false);
  expect(flow.contains(host.querySelector(".chapter-paper footer"))).toBe(false);
});
