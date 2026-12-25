export const REFERENCE_ROLES = ["character","avatar","scenery","scene"] as const;
export type ReferenceRole = typeof REFERENCE_ROLES[number];
export function isReferenceRole(value:unknown): value is ReferenceRole {
  return typeof value==="string" && REFERENCE_ROLES.some(role=>role===value);
}
export function referenceReplacementRequired(existing:{asset_id:string}|null|undefined,selectedId:string):boolean{
  return !!existing && !!selectedId && existing.asset_id!==selectedId;
}