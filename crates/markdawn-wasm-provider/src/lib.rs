//! Constant provider descriptors need no allocator in a Wasm side module.

use abi::{NtsInjectionTarget, NtsOptionalString, NtsString};
pub use ntreesitter_abi as abi;
pub use ntreesitter_provider::{GrammarDescriptor, InjectionTarget};

#[cfg(target_arch = "wasm32")]
mod allocator {
    use std::alloc::{GlobalAlloc, Layout};

    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn markdawn_plugin_alloc(size: usize, align: usize) -> *mut u8;
        fn markdawn_plugin_dealloc(pointer: *mut u8, size: usize, align: usize);
    }

    struct HostAllocator;

    // SAFETY: the loader binds these imports to the host allocator in the same
    // linear memory. Allocations never pass to an independent module heap.
    unsafe impl GlobalAlloc for HostAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            unsafe { markdawn_plugin_alloc(layout.size(), layout.align()) }
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { markdawn_plugin_dealloc(pointer, layout.size(), layout.align()) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: HostAllocator = HostAllocator;
}

pub const fn string(value: &str) -> NtsString {
    NtsString {
        data: value.as_ptr(),
        len: value.len() as u64,
    }
}

pub const fn strings<const N: usize>(values: &[&str]) -> [NtsString; N] {
    assert!(values.len() == N);
    let mut result = [NtsString {
        data: core::ptr::null(),
        len: 0,
    }; N];
    let mut i = 0;
    while i < N {
        result[i] = string(values[i]);
        i += 1;
    }
    result
}

pub const fn optional(value: Option<&str>) -> NtsOptionalString {
    match value {
        Some(value) => NtsOptionalString {
            present: 1,
            reserved: 0,
            value: string(value),
        },
        None => NtsOptionalString {
            present: 0,
            reserved: 0,
            value: NtsString {
                data: core::ptr::null(),
                len: 0,
            },
        },
    }
}

pub const fn injections<const N: usize>(values: &[InjectionTarget]) -> [NtsInjectionTarget; N] {
    assert!(values.len() == N);
    let mut result = [NtsInjectionTarget {
        id: string(""),
        required: 0,
        reserved: 0,
    }; N];
    let mut i = 0;
    while i < N {
        result[i] = NtsInjectionTarget {
            id: string(values[i].id),
            required: values[i].required as u32,
            reserved: 0,
        };
        i += 1;
    }
    result
}

// [spec:mw:req:bun-ink.grammar-modules]
#[macro_export]
macro_rules! export_provider {
    ($entry:ident, $descriptor:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $entry() -> *const $crate::abi::NtsProvider {
            use $crate::abi::*;
            const D: $crate::GrammarDescriptor = $descriptor;
            const ALIASES: [NtsString; D.language_aliases.len()] =
                $crate::strings(D.language_aliases);
            const INJECTION_ALIASES: [NtsString; D.injection_aliases.len()] =
                $crate::strings(D.injection_aliases);
            const EXTENSIONS: [NtsString; D.file_extensions.len()] =
                $crate::strings(D.file_extensions);
            const FILENAMES: [NtsString; D.exact_filenames.len()] =
                $crate::strings(D.exact_filenames);
            const INJECTIONS: [NtsInjectionTarget; D.possible_injections.len()] =
                $crate::injections(D.possible_injections);
            // Const promotion retains all descriptor storage without a module-local heap.
            const PROVIDER: NtsProvider = NtsProvider {
                struct_size: PROVIDER_STRUCT_SIZE,
                provider_schema_version: D.schema_version,
                parser_abi: D.parser_abi,
                reserved_header: 0,
                canonical_id: $crate::string(D.canonical_id),
                display_name: $crate::string(D.display_name),
                language_aliases: NtsStringList {
                    data: ALIASES.as_ptr(),
                    len: ALIASES.len() as u64,
                },
                injection_aliases: NtsStringList {
                    data: INJECTION_ALIASES.as_ptr(),
                    len: INJECTION_ALIASES.len() as u64,
                },
                file_extensions: NtsStringList {
                    data: EXTENSIONS.as_ptr(),
                    len: EXTENSIONS.len() as u64,
                },
                exact_filenames: NtsStringList {
                    data: FILENAMES.as_ptr(),
                    len: FILENAMES.len() as u64,
                },
                highlights: $crate::optional(D.highlights),
                injections: $crate::optional(D.injections),
                locals: $crate::optional(D.locals),
                possible_injections: NtsInjectionList {
                    data: INJECTIONS.as_ptr(),
                    len: INJECTIONS.len() as u64,
                },
                provenance: NtsProviderProvenance {
                    upstream_repository: $crate::string(D.provenance.upstream_repository),
                    upstream_revision: $crate::string(D.provenance.upstream_revision),
                    grammar_blake3: $crate::string(D.provenance.grammar_blake3),
                    generated_parser_blake3: $crate::string(D.provenance.generated_parser_blake3),
                    generator: $crate::string(D.provenance.generator),
                    generator_version: $crate::string(D.provenance.generator_version),
                },
                language: Some(D.language.into_raw()),
                reserved: [0; 4],
            };
            &PROVIDER
        }
    };
}

#[cfg(not(target_arch = "wasm32"))]
pub fn manifest(descriptors: &[GrammarDescriptor]) -> String {
    serde_json::to_string(
        &descriptors
            .iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.canonical_id,
                    "aliases": d.language_aliases,
                    "injectionAliases": d.injection_aliases,
                    "injections": d.possible_injections.iter().map(|target| serde_json::json!({
                        "id": target.id, "required": target.required
                    })).collect::<Vec<_>>(),
                    "file": format!("{}.wasm", d.canonical_id),
                })
            })
            .collect::<Vec<_>>(),
    )
    .expect("descriptor metadata is JSON")
}

#[cfg(test)]
mod tests {
    export_provider!(nts_init_json, nts_lang_json::DESCRIPTOR);

    // [spec:mw:req:bun-ink.grammar-modules/test]
    #[test]
    fn constant_descriptor_matches_native_provider() {
        // SAFETY: the macro returns immutable, promoted storage for the process lifetime.
        let provider = unsafe { ntreesitter_plugin::validate_provider(nts_init_json()) }.unwrap();
        let actual = provider.descriptor();
        let expected = nts_lang_json::DESCRIPTOR;
        assert_eq!(actual.canonical_id, expected.canonical_id);
        assert_eq!(actual.language_aliases, expected.language_aliases);
        assert_eq!(actual.injection_aliases, expected.injection_aliases);
        assert_eq!(actual.file_extensions, expected.file_extensions);
        assert_eq!(actual.exact_filenames, expected.exact_filenames);
        assert_eq!(actual.highlights, expected.highlights);
        assert_eq!(actual.injections, expected.injections);
        assert_eq!(actual.locals, expected.locals);
        assert_eq!(actual.possible_injections, expected.possible_injections);
        assert_eq!(actual.provenance, expected.provenance);
        assert_eq!(actual.parser_abi, expected.parser_abi);
    }

    export_provider!(
        nts_init_unicode,
        ntreesitter_provider::GrammarDescriptor {
            display_name: "JSON 🦀",
            language_aliases: &["json-alias"],
            highlights: Some(""),
            injections: None,
            locals: None,
            ..nts_lang_json::DESCRIPTOR
        }
    );

    // [spec:mw:req:bun-ink.grammar-modules/test]
    #[test]
    fn provider_preserves_utf8_and_empty_versus_absent_queries() {
        let pointer = nts_init_unicode();
        assert_eq!(pointer, nts_init_unicode());
        // SAFETY: the macro's promoted descriptor and its UTF-8 bytes live forever.
        let provider = unsafe { ntreesitter_plugin::validate_provider(pointer) }.unwrap();
        let descriptor = provider.descriptor();
        assert_eq!(descriptor.display_name, "JSON 🦀");
        assert_eq!(descriptor.language_aliases, &["json-alias"]);
        assert_eq!(descriptor.highlights, Some(""));
        assert_eq!(descriptor.injections, None);
        assert_eq!(descriptor.locals, None);
        let manifest: serde_json::Value =
            serde_json::from_str(&super::manifest(&[descriptor])).unwrap();
        assert_eq!(manifest[0]["aliases"][0], "json-alias");
        assert_eq!(manifest[0]["file"], "json.wasm");
        assert_eq!(manifest[0]["injections"], serde_json::json!([]));
    }
}
