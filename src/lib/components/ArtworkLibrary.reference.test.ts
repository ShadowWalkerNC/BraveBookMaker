import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import type { Book, BookWithPages, Page } from "../types";

vi.mock("svelte",()=>vi.importActual<typeof import("svelte")>("../../../node_modules/svelte/src/index-client.js"));
vi.mock("svelte/internal/init-operations",()=>vi.importActual("../../../node_modules/svelte/src/internal/init-operations.js"));
vi.mock("@tauri-apps/api/core",()=>({invoke:vi.fn()}));
import {invoke} from "@tauri-apps/api/core";
import ArtworkLibrary from "./ArtworkLibrary.svelte";

const api=vi.mocked(invoke);
const id="ast_"+"a".repeat(64), oldId="ast_"+"b".repeat(64), coverId="ast_"+"c".repeat(64);
const asset={id,role:"character",label:"Reference source",metadata:"Author-supplied fixture note",provenance:"unverified/private",bytes_len:100};
const cover={...asset,id:coverId,role:"cover",label:"Cover-only source"};
const book:Book={id:"book-1",title:"Human manuscript fixture",author:"QA",age_band:"7-9",page_count:4,written_pages:1,trim:"square-8x8",cover_color:"#334b76",cover_image:null,cover_alt:"",dedication:"",credits:"",is_sample:false,created_at:"1",updated_at:"2"};
const page:Page={id:"page-1",position:1,text:"Fixture manuscript, unchanged.",text_align:"left",font_size:"md",layout:"art-top",image_file:null,image_alt:"",caption:"",image_fit:"contain",audio_file:null};
const full:BookWithPages={book,pages:[page]};
const target={book_id:book.id,page_id:null,revision:"target-r",current_image:null,assignment:null};
const slot=(assetId:string,label:string)=>({asset_id:assetId,sha256:assetId.slice(4),role:"character",label,source_note:"Original-source note",provenance:"unverified/private"});
const board=(rev:string,slots:ReturnType<typeof slot>[])=>({target:{...target},revision:rev,slots});
let importResult:typeof asset|null=cover;
let galleryRecords=[asset,cover];
let current=board("old",[slot(oldId,"Previous reference")]);
let staleOnce=false;
let returnForeignPage=false;
let host:HTMLElement;
let app:ReturnType<typeof mount>;
function button(name:string,within:ParentNode=host):HTMLButtonElement{
  const value=Array.from(within.querySelectorAll<HTMLButtonElement>("button")).find(b=>b.textContent?.trim()===name);
  if(!value)throw new Error("Missing button: "+name);
  return value;
}
function select(label:string,value:string){
  const owner=Array.from(host.querySelectorAll("label")).find(l=>l.textContent?.trim().startsWith(label));
  const el=owner?.querySelector("select");if(!el)throw new Error("Missing select "+label);
  el.value=value;el.dispatchEvent(new Event("change",{bubbles:true}));flushSync();
}
async function waitForText(value:string){
  await vi.waitFor(()=>{flushSync();expect(host.textContent).toContain(value);});
}
async function launch(){
  host=document.createElement("div");document.body.appendChild(host);
  app=mount(ArtworkLibrary,{target:host,props:{onBack:vi.fn()}});flushSync();
  await vi.waitFor(()=>{flushSync();expect(button("View scene references").disabled).toBe(false);});
}
beforeEach(()=>{
  api.mockReset();importResult=cover;galleryRecords=[asset,cover];current=board("old",[slot(oldId,"Previous reference")]);staleOnce=false;returnForeignPage=false;
  api.mockImplementation((async (command:string,args:any)=>{
    switch(command){
      case "list_review_artwork":return galleryRecords;
      case "import_review_artwork":return importResult;
      case "thumbnail_review_artwork":
        if(args.id===oldId)throw new Error("Source removed");
        return "data:image/png;base64,MOCK_URI_ONLY";
      case "list_books":return [book];
      case "get_book":return full;
      case "review_scene_reference_board":
        if(args.pageId&&returnForeignPage)return {...current,target:{...current.target,book_id:"foreign"}};
        return current;
      case "save_scene_reference":
        if(staleOnce){staleOnce=false;current=board("refreshed",current.slots);throw new Error("Scene reference board changed. Refresh before saving.");}
        current=board("saved",[slot(id,"Reference source")]);return current;
      case "remove_scene_reference":current=board("removed",[]);return current;
      default:throw new Error("Unexpected command "+command);
    }
  }) as typeof invoke);
});
afterEach(()=>{if(app)unmount(app);host?.remove();});

describe("review scene references UI with mocked local commands",()=>{
  it("does not issue detached refresh or thumbnail requests when import completes after leaving the library",async()=>{
    await launch();
    let finish!: (value:typeof asset|null)=>void;
    const fallback=api.getMockImplementation()!;
    api.mockImplementation(((command:string,args:any)=>command==="import_review_artwork"
      ? new Promise<typeof asset|null>(resolve=>{finish=resolve;})
      : fallback(command,args)) as typeof invoke);
    const label=host.querySelector<HTMLInputElement>("input[maxlength='120']")!;
    label.value="Pending original";label.dispatchEvent(new Event("input",{bubbles:true}));flushSync();
    button("Choose image and import").click();
    await vi.waitFor(()=>expect(api.mock.calls.filter(call=>call[0]==="import_review_artwork")).toHaveLength(1));
    const oldHost=host;
    await unmount(app);
    app=undefined!;
    oldHost.remove();
    await launch();
    const priorReads=api.mock.calls.filter(call=>call[0]==="list_review_artwork"||call[0]==="thumbnail_review_artwork").length;
    // Native import may finish despite leaving this view. Its result may be
    // available on a subsequent intentional refresh; no detached view requests.
    finish({...asset,id:"ast_"+"e".repeat(64),label:"Pending original"});
    await new Promise(resolve=>setTimeout(resolve,30));
    flushSync();
    expect(api.mock.calls.filter(call=>call[0]==="list_review_artwork"||call[0]==="thumbnail_review_artwork")).toHaveLength(priorReads);
    expect(host.querySelector("[role='status']")).toBeNull();
    expect(host.textContent).not.toContain("Pending original");
  });

  it("reports the existing original role and ID when identical bytes were requested under another role",async()=>{
    await launch();
    select("Type","character");
    const label=host.querySelector<HTMLInputElement>("input[maxlength='120']")!;
    label.value="New character role";
    label.dispatchEvent(new Event("input",{bubbles:true}));
    flushSync();
    button("Choose image and import").click();
    await waitForText("Already in artwork library");
    expect(api).toHaveBeenCalledWith("import_review_artwork",expect.objectContaining({role:"character",label:"New character role"}));
    const notice=host.querySelector("[role='status']")!.textContent??"";
    expect(notice).toContain("Cover-only source");
    expect(notice).toContain("cover");
    expect(notice).toContain(coverId);
    expect(notice).toContain("Choose existing artwork or select a different image");
    expect(notice).not.toContain("Artwork saved locally");
    expect(host.textContent).toContain("Saved artwork (2)");
    expect(api.mock.calls.some(call=>call[0]==="edit_review_artwork")).toBe(false);
  });

  it("reports newly available artwork accurately and preserves form on picker cancellation",async()=>{
    importResult=null;await launch();
    const label=host.querySelector<HTMLInputElement>("input[maxlength='120']")!;
    label.value="Fresh source";label.dispatchEvent(new Event("input",{bubbles:true}));flushSync();
    button("Choose image and import").click();
    await vi.waitFor(()=>{flushSync();expect(api.mock.calls.filter(call=>call[0]==="import_review_artwork")).toHaveLength(1);expect(button("Choose image and import").closest("fieldset")?.disabled).toBe(false);expect(button("View scene references").disabled).toBe(false);});
    expect(label.value).toBe("Fresh source");
    expect(host.querySelector("[role='status']")).toBeNull();
    const fresh={...asset,id:"ast_"+"d".repeat(64),role:"page",label:"Fresh source",metadata:""};
    importResult=fresh;galleryRecords=[asset,cover,fresh];
    flushSync();
    button("Choose image and import").click();
    await vi.waitFor(()=>{flushSync();expect(api.mock.calls.filter(call=>call[0]==="import_review_artwork")).toHaveLength(2);});
    await waitForText("Artwork available in library");
    expect(host.textContent).toContain("Saved artwork (3)");
    expect(host.querySelector("[role='status']")!.textContent).toContain("Rights remain unverified");
  });

  it("requires confirmed replacement, recovers stale target, saves by stable ID and removes only after confirmation",async()=>{
    staleOnce=true;await launch();
    const article=Array.from(host.querySelectorAll("article")).find(a=>a.textContent?.includes("Cover-only source"))!;
    expect(Array.from(article.querySelectorAll("button")).some(b=>b.textContent?.trim()==="Use as reference")).toBe(false);
    button("Use as reference").click();await waitForText("Human manuscript fixture");
    select("Book","book-1");await waitForText("Previous reference");
    expect(host.textContent).toContain("Reference image unavailable");
    expect(button("Save selected scene reference").disabled).toBe(true);
    expect(api.mock.calls.some(call=>call[0]==="save_scene_reference")).toBe(false);
    const checkbox=host.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    checkbox.click();flushSync();
    button("Save selected scene reference").click();
    await waitForText("Refresh before saving.");
    expect(host.querySelector(".reference-board")).toBeNull();
    button("Refresh destination").click();await waitForText("Previous reference");
    expect(button("Save selected scene reference").disabled).toBe(true);
    host.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();flushSync();
    button("Save selected scene reference").click();await waitForText("Reference saved locally.");
    expect(api).toHaveBeenCalledWith("save_scene_reference",expect.objectContaining({assetId:id,replace:true,expected:expect.objectContaining({revision:"refreshed"})}));
    expect(host.querySelector(".reference-board img")?.getAttribute("src")).toBe("data:image/png;base64,MOCK_URI_ONLY");
    button("Remove character reference").click();flushSync();
    expect(api.mock.calls.some(call=>call[0]==="remove_scene_reference")).toBe(false);
    button("Cancel removal").click();flushSync();
    button("Remove character reference").click();flushSync();
    button("Confirm remove character reference").click();await waitForText("Original artwork remains");
    expect(api).toHaveBeenCalledWith("remove_scene_reference",expect.objectContaining({role:"character",confirm:true}));
    expect(host.textContent).toContain("No character reference saved.");
    expect(host.textContent).toContain("Reference source");
  });

  it("loads saved board on revisit and refuses mismatched foreign page target rather than showing stale references",async()=>{
    current=board("saved",[slot(id,"Reference source")]);returnForeignPage=true;
    await launch();button("View scene references").click();await waitForText("Human manuscript fixture");
    select("Book","book-1");await waitForText("Original-source note");
    expect(host.querySelector(".reference-board img")).not.toBeNull();
    select("Destination","page-1");await waitForText("Reference target did not match");
    expect(host.querySelector(".reference-board")).toBeNull();
    expect(api.mock.calls.some(call=>call[0]==="save_scene_reference"||call[0]==="remove_scene_reference")).toBe(false);
  });
});