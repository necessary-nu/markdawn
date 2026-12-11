import {readFileSync} from 'node:fs';
import {__pluginHost, grammarRuntime, registerGrammarProvider, setGrammarLoader} from '../wasm/markdawn_wasm_bindgen.js';

type Entry = {
  id: string;
  aliases: string[];
  injectionAliases: string[];
  injections: {id: string; required: boolean}[];
  file: string;
};
type Host = WebAssembly.Exports & {
  memory: WebAssembly.Memory;
  __stack_pointer: WebAssembly.Global;
  markdawn_plugin_alloc(size: number, alignment: number): number;
  markdawn_plugin_dealloc(pointer: number, size: number, alignment: number): void;
};

const host = __pluginHost as Host;
const runtime = grammarRuntime() as {abi: number; memory: WebAssembly.Memory; table: WebAssembly.Table};
const table = runtime.table;
const root = new URL('../wasm/grammars/', import.meta.url);
const manifest = JSON.parse(readFileSync(new URL('manifest.json', root), 'utf8')) as {abi: number; grammars: Entry[]};
if (manifest.abi !== runtime.abi || manifest.abi !== 1) throw new Error('Unsupported grammar manifest ABI');
const entries = new Map<string, Entry>();
const injectionEntries = new Map<string, Entry>();
for (const entry of manifest.grammars) {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(entry.id) || entry.file !== `${entry.id}.wasm`) throw new Error('Invalid grammar manifest entry');
  for (const hint of [entry.id, ...entry.aliases]) {
    if (entries.has(hint)) throw new Error(`Conflicting grammar alias: ${hint}`);
    entries.set(hint, entry);
  }
  for (const hint of [entry.id, ...entry.injectionAliases]) {
    const previous = injectionEntries.get(hint);
    if (previous && previous !== entry) throw new Error(`Conflicting injection alias: ${hint}`);
    injectionEntries.set(hint, entry);
  }
}

const loaded = new Map<string, WebAssembly.Instance>();
const loading = new Set<string>();
const failures = new Map<string, Error>();

function memoryInfo(module: WebAssembly.Module): {size: number; alignment: number; slots: number; tableAlignment: number} {
  const sections = WebAssembly.Module.customSections(module, 'dylink.0');
  if (sections.length !== 1) throw new Error('Grammar is not a Wasm side module');
  const bytes = new Uint8Array(sections[0]!);
  let cursor = 0;
  function uint(): number {
    let value = 0;
    for (let shift = 0; shift < 35; shift += 7) {
      const byte = bytes[cursor++];
      if (byte === undefined || (shift === 28 && byte > 15)) throw new Error('Invalid dylink integer');
      value += (byte & 127) * 2 ** shift;
      if (!(byte & 128)) return value;
    }
    throw new Error('Invalid dylink integer');
  }
  while (cursor < bytes.length) {
    const kind = uint();
    const length = uint();
    const end = cursor + length;
    if (end > bytes.length) throw new Error('Truncated dylink section');
    if (kind === 1) {
      const size = uint(), alignment = uint(), slots = uint(), tableAlignment = uint();
      if (cursor !== end || alignment > 20 || tableAlignment > 10 || size > 256 * 1024 * 1024 || slots > 100_000) {
        throw new Error('Unsupported grammar memory requirements');
      }
      return {size, alignment: 2 ** alignment, slots, tableAlignment: 2 ** tableAlignment};
    }
    cursor = end;
  }
  throw new Error('Missing grammar memory requirements');
}

// Side modules share the host memory, stack and funcref table. Data relocations
// must run after GOT entries resolve and before any descriptor is inspected.
// [spec:mw:req:bun-ink.grammar-loading]
function instantiate(entry: Entry): WebAssembly.Instance {
  const module = new WebAssembly.Module(readFileSync(new URL(entry.file, root)));
  const imports = WebAssembly.Module.imports(module);
  const exports = new Set(WebAssembly.Module.exports(module).map(value => value.name));
  const info = memoryInfo(module);
  const base = host.markdawn_plugin_alloc(info.size, info.alignment);
  if (!base) throw new Error('Could not allocate grammar memory');
  const tableBase = Math.ceil(table.length / info.tableAlignment) * info.tableAlignment;
  const firstSlot = table.length;
  const gotFunctions = imports.filter(value => value.module === 'GOT.func');
  let reserved = 0;
  try {
    reserved = tableBase - table.length + info.slots + gotFunctions.length;
    table.grow(reserved);
    const env: Record<string, WebAssembly.ImportValue> = {
      memory: runtime.memory, __indirect_function_table: table, __stack_pointer: host.__stack_pointer,
      __memory_base: base, __table_base: tableBase,
    };
    const functions: Record<string, WebAssembly.Global> = {};
    const memory: Record<string, WebAssembly.Global> = {};
    for (const value of imports) {
      if (value.module === 'env') {
        if (!(value.name in env)) {
          const symbol = host[value.name];
          if (symbol === undefined) throw new Error(`Missing host symbol: ${value.name}`);
          env[value.name] = symbol;
        }
      } else if (value.module === 'GOT.func') {
        functions[value.name] = new WebAssembly.Global({value: 'i32', mutable: true}, 0);
      } else if (value.module === 'GOT.mem') {
        const symbol = host[value.name];
        if (!(symbol instanceof WebAssembly.Global) && !exports.has(value.name)) throw new Error(`Missing host data: ${value.name}`);
        memory[value.name] = new WebAssembly.Global({value: 'i32', mutable: true}, symbol instanceof WebAssembly.Global ? symbol.value : 0);
      } else throw new Error(`Unsupported grammar import: ${value.module}.${value.name}`);
    }
    const instance = new WebAssembly.Instance(module, {env, 'GOT.func': functions, 'GOT.mem': memory});
    let slot = tableBase + info.slots;
    for (const [name, global] of Object.entries(functions)) {
      const fn = instance.exports[name] ?? host[name];
      if (typeof fn !== 'function') throw new Error(`Missing grammar function: ${name}`);
      table.set(slot, fn);
      global.value = slot++;
    }
    for (const [name, global] of Object.entries(memory)) {
      const own = instance.exports[name];
      if (own instanceof WebAssembly.Global) global.value = base + Number(own.value);
    }
    const relocate = instance.exports.__wasm_apply_data_relocs;
    if (typeof relocate === 'function') relocate();
    const initialize = instance.exports.__wasm_call_ctors;
    if (typeof initialize === 'function') initialize();
    const provider = instance.exports[`nts_init_${entry.id.replaceAll('-', '_')}`];
    if (typeof provider !== 'function') throw new Error(`Missing provider entry: ${entry.id}`);
    registerGrammarProvider(provider());
    return instance;
  } catch (error) {
    // Failed modules have not published pointers. Clear their table references
    // before freeing their data; successful modules live with the registry.
    for (let index = firstSlot; index < Math.min(firstSlot + reserved, table.length); index++) table.set(index, null);
    host.markdawn_plugin_dealloc(base, info.size, info.alignment);
    throw error;
  }
}

function ensure(entry: Entry, retry: boolean): void {
  if (loaded.has(entry.id) || loading.has(entry.id)) return;
  if (!retry && failures.has(entry.id)) throw failures.get(entry.id)!;
  failures.delete(entry.id);
  loading.add(entry.id);
  try {
    for (const target of entry.injections) {
      const dependency = injectionEntries.get(target.id);
      if (dependency) ensure(dependency, retry);
      else if (target.required) throw new Error(`Missing required grammar: ${target.id}`);
    }
    loaded.set(entry.id, instantiate(entry));
  } catch (cause) {
    const error = new Error(`Cannot load grammar ${entry.id}: ${cause instanceof Error ? cause.message : String(cause)}`, {cause});
    failures.set(entry.id, error);
    throw error;
  } finally { loading.delete(entry.id); }
}

export function availableLanguages(): string[] { return manifest.grammars.map(entry => entry.id); }
export function loadedLanguages(): string[] { return [...loaded.keys()]; }

// [spec:mw:req:bun-ink.grammar-loading]
export function loadLanguage(language: string): boolean {
  if (typeof language !== 'string') throw new TypeError('language must be a string');
  const entry = entries.get(language);
  if (!entry) return false;
  ensure(entry, true);
  return true;
}

setGrammarLoader((language: string) => {
  const entry = entries.get(language);
  if (entry) ensure(entry, false);
});
