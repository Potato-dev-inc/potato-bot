// Writes the sandbox tool specs the Node brain offers to `../app/src-tauri/resources/brain-tools.json`, so an agent brain (`potato/acp_brain.rs`)
// offers the same tools with the same words. Run after a change to `src/core/sandbox-tools.ts`: `node scripts/export-tools.ts`.
import { writeFileSync } from "node:fs";
import { sandboxToolSpecs } from "../src/core/sandbox-tools.ts";

const out = new URL("../../app/src-tauri/resources/brain-tools.json", import.meta.url);
writeFileSync(out, JSON.stringify(sandboxToolSpecs(), null, 1) + "\n");
console.log(`wrote ${sandboxToolSpecs().length} tool specs`);
