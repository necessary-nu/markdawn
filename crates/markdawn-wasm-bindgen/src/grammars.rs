use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

use markdawn::{DynamicHighlighter, HighlightError, SyntaxHighlighter, SyntaxSpan};
use ntreesitter::{DynamicRegistry, RegistryBuilder};
use wasm_bindgen::prelude::*;

use crate::js_err;

static REGISTRY: OnceLock<Arc<DynamicRegistry>> = OnceLock::new();
thread_local! {
    static LOADER: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

fn registry() -> &'static Arc<DynamicRegistry> {
    REGISTRY.get_or_init(|| {
        Arc::new(DynamicRegistry::new(
            RegistryBuilder::new()
                .build()
                .expect("empty registry is valid"),
        ))
    })
}

#[wasm_bindgen(js_name = setGrammarLoader)]
pub fn set_grammar_loader(loader: js_sys::Function) {
    LOADER.with(|current| *current.borrow_mut() = Some(loader));
}

#[wasm_bindgen(js_name = grammarRuntime)]
pub fn grammar_runtime() -> Result<JsValue, JsValue> {
    let runtime = js_sys::Object::new();
    js_sys::Reflect::set(&runtime, &"abi".into(), &1.into())?;
    js_sys::Reflect::set(&runtime, &"memory".into(), &wasm_bindgen::memory())?;
    js_sys::Reflect::set(&runtime, &"table".into(), &wasm_bindgen::function_table())?;
    Ok(runtime.into())
}

// [spec:mw:req:bun-ink.grammar-loading]
pub struct LazyHighlighter(DynamicHighlighter);

pub fn highlighter() -> LazyHighlighter {
    LazyHighlighter(DynamicHighlighter::new(registry().clone()))
}

impl SyntaxHighlighter for LazyHighlighter {
    fn highlight(
        &mut self,
        language: &str,
        source: &str,
    ) -> Result<Vec<SyntaxSpan>, HighlightError> {
        let loader = LOADER.with(|current| current.borrow().clone());
        if let Some(loader) = loader {
            loader
                .call1(&JsValue::NULL, &JsValue::from_str(language))
                .map_err(|error| {
                    let message = js_sys::Reflect::get(&error, &JsValue::from_str("message"))
                        .ok()
                        .and_then(|value| value.as_string())
                        .or_else(|| error.as_string())
                        .unwrap_or_else(|| "grammar loading failed".into());
                    HighlightError::new(message)
                })?;
        }
        self.0.highlight(language, source)
    }

    fn take_diagnostics(&mut self) -> Vec<HighlightError> {
        self.0.take_diagnostics()
    }
}

/// Register a provider from a retained, trusted side module in this memory.
///
/// # Safety
/// The descriptor and every nested pointer must address valid initialized
/// storage, and its function indices must belong to this module's shared table.
/// The loader retains that storage and the module for the registry lifetime.
// [spec:mw:req:bun-ink.grammar-loading]
#[wasm_bindgen(js_name = registerGrammarProvider)]
pub unsafe fn register_grammar_provider(pointer: u32) -> Result<(), JsValue> {
    let provider =
        unsafe { ntreesitter_plugin::validate_provider(pointer as *const _) }.map_err(js_err)?;
    provider.register(registry()).map_err(js_err)?;
    Ok(())
}

/// Allocate zeroed side-module storage using the host's allocator.
#[unsafe(no_mangle)]
pub extern "C" fn markdawn_plugin_alloc(size: usize, align: usize) -> *mut u8 {
    Layout::from_size_align(size.max(1), align)
        .ok()
        .map_or(std::ptr::null_mut(), |layout| unsafe {
            alloc_zeroed(layout)
        })
}

/// Release storage that has not been published to the registry.
///
/// # Safety
/// `pointer`, `size`, and `align` must describe a live allocation returned by
/// `markdawn_plugin_alloc`, with no outstanding references into that allocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn markdawn_plugin_dealloc(pointer: *mut u8, size: usize, align: usize) {
    if let Ok(layout) = Layout::from_size_align(size.max(1), align)
        && !pointer.is_null()
    {
        unsafe { dealloc(pointer, layout) };
    }
}
