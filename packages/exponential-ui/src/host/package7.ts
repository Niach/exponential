// VAPP-315: the format 7 package API as its own entry (`@exponential_app/eui/host/package7`):
// the envelope (kinds, refusals, content address, Ed25519 over the hash, uses
// pinned by hash), BLAKE3 and the mechanical format 6 -> 7 converter. Kept out
// of `./host` so a renderer that only shows surfaces never loads it.
export * from "./blake3"
export * from "./envelope"
export * from "./convert6to7"
export { catalogExtensionId, catalogFromEnvelope, resolveCatalogUses, type CatalogResolution } from "./catalogs7"
