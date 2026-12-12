import {
  AnsiParser as WasmAnsiParser,
  highlightToAnsi as wasmHighlightToAnsi,
  parseToAnsi as wasmParseToAnsi,
} from '../wasm/markdawn_wasm_bindgen.js';
export {availableLanguages, loadedLanguages, loadLanguage} from './grammars';

// [spec:mw:def:bun-ink.ansi-api+2]
export interface AnsiOptions {
  width?: number;
  colorDepth?: 0 | 16 | 256 | 24;
  hyperlinks?: boolean;
  highlight?: boolean;
  maxInputBytes?: number;
  /** `'omit'` (default) drops raw HTML; `'literal'` shows its source as plain text. */
  rawHtml?: 'omit' | 'literal';
}

export type AnsiEvent =
  | {type: 'upsert'; id: string; provisional: boolean; ansi: string}
  | {type: 'delete'; id: string};

function wasmOptions(options?: AnsiOptions | null): AnsiOptions | null | undefined {
  if (!options || typeof options !== 'object' || Array.isArray(options)) return options;
  return Object.fromEntries(Object.entries(options).filter(([, value]) => value !== undefined));
}

export function parseToAnsi(source: string, options?: AnsiOptions | null): string {
  if (typeof source !== 'string') throw new TypeError('source must be a string');
  return wasmParseToAnsi(source, wasmOptions(options));
}

/**
 * Highlight `code` as `language` without Markdown: syntax colours, tabs
 * expanded and lines wrapped to `width`, with no code-block background.
 * An unknown or unselected language returns the code uncoloured.
 */
// [spec:mw:def:bun-ink.ansi-api+2]
export function highlightToAnsi(code: string, language: string, options?: AnsiOptions | null): string {
  if (typeof code !== 'string') throw new TypeError('code must be a string');
  if (typeof language !== 'string') throw new TypeError('language must be a string');
  return wasmHighlightToAnsi(code, language, wasmOptions(options));
}

// [spec:mw:req:bun-ink.lifecycle]
export class AnsiParser implements Disposable {
  #parser: WasmAnsiParser | undefined;
  #pendingSurrogate = '';

  constructor(options?: AnsiOptions | null) {
    this.#parser = new WasmAnsiParser(wasmOptions(options));
  }

  get #live(): WasmAnsiParser {
    if (!this.#parser) throw new Error('AnsiParser is disposed');
    return this.#parser;
  }

  pushStr(chunk: string): void {
    if (typeof chunk !== 'string') throw new TypeError('chunk must be a string');
    const parser = this.#live;
    const combined = this.#pendingSurrogate + chunk;
    const last = combined.charCodeAt(combined.length - 1);
    const pending = last >= 0xD800 && last <= 0xDBFF ? combined.slice(-1) : '';
    parser.pushStr(pending ? combined.slice(0, -1) : combined);
    this.#pendingSurrogate = pending;
  }
  finish(): void {
    const parser = this.#live;
    if (this.#pendingSurrogate) {
      parser.pushStr(this.#pendingSurrogate);
      this.#pendingSurrogate = '';
    }
    parser.finish();
  }
  setSource(source: string): void {
    if (typeof source !== 'string') throw new TypeError('source must be a string');
    this.#live.setSource(source);
    this.#pendingSurrogate = '';
  }
  setOptions(options?: AnsiOptions | null): void { this.#live.setOptions(wasmOptions(options)); }
  takeDiagnostics(): string[] { return this.#live.takeDiagnostics() as string[]; }
  renderAnsi(): string { return this.#live.renderAnsi(); }
  takeEvents(): AnsiEvent[] { return this.#live.takeEvents() as AnsiEvent[]; }

  free(): void {
    const parser = this.#parser;
    this.#parser = undefined;
    this.#pendingSurrogate = '';
    parser?.free();
  }

  [Symbol.dispose](): void { this.free(); }
}
