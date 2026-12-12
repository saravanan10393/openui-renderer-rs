// Where the reference implementation is installed: `npm install` in this folder puts it in
// node_modules here. Override with OPENUI_REFERENCE_DIR: a node_modules directory that
// holds @openuidev/lang-core and zod.
import path from "node:path";
import { pathToFileURL } from "node:url";

const here = path.dirname(new URL(import.meta.url).pathname);
const modules = process.env.OPENUI_REFERENCE_DIR ?? path.resolve(here, "node_modules");

export const REF = pathToFileURL(path.join(modules, "@openuidev/lang-core/dist/index.mjs")).href;
export const ZOD = pathToFileURL(path.join(modules, "zod/v4/index.js")).href;
// Real programs to add to the corpus: a folder of .openui files, if OPENUI_SCRIPTS_DIR names one.
export const SCRIPTS = process.env.OPENUI_SCRIPTS_DIR ? path.resolve(process.env.OPENUI_SCRIPTS_DIR) : null;
export const FIXTURES = path.resolve(here, "../fixtures");
