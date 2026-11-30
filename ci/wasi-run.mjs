// Runs a wasm32-wasip1 program under Node's WASI, with the environment variables given as NAME=value after it:
//   node ci/wasi-run.mjs program.wasm UNTESSELLATOR_THREADS=4
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
const [wasm, ...vars] = process.argv.slice(2);
const env = Object.fromEntries(vars.map((v) => [v.slice(0, v.indexOf('=')), v.slice(v.indexOf('=') + 1)]));
const wasi = new WASI({ version: 'preview1', args: [wasm], env, returnOnExit: true });
const module = await WebAssembly.compile(await readFile(wasm));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
process.exitCode = wasi.start(instance);
