import {describe,expect,it} from "vitest";
import {REFERENCE_ROLES,isReferenceRole,referenceReplacementRequired} from "./referenceRoles";
describe("scene reference role admission",()=>{
  it("accepts only explicit character, avatar, scenery and scene roles",()=>{
    for(const role of REFERENCE_ROLES) expect(isReferenceRole(role)).toBe(true);
    for(const role of ["cover","page","Scene","",null,1,{},["scene"]])expect(isReferenceRole(role)).toBe(false);
  });
  it("requires replacement only when a different existing slot is selected",()=>{
    expect(referenceReplacementRequired({asset_id:"a"},"b")).toBe(true);
    expect(referenceReplacementRequired({asset_id:"a"},"a")).toBe(false);
    expect(referenceReplacementRequired(null,"b")).toBe(false);
  });
});