fn main() {
    if std::env::var("TARGET").as_deref() != Ok("wasm32-unknown-unknown")
        || std::env::var_os("CARGO_FEATURE_DYNAMIC_GRAMMARS").is_none()
    {
        return;
    }
    for argument in [
        "--export-table",
        "--growable-table",
        "--export=__stack_pointer",
    ] {
        println!("cargo:rustc-link-arg-cdylib={argument}");
    }
    // Side-module references cannot retain host C functions. These exports
    // belong only to this core, not to unrelated dependency cdylibs.
    for name in [
        "isalnum", "isalpha", "isblank", "iscntrl", "isdigit", "isgraph", "islower", "isprint",
        "ispunct", "isspace", "isupper", "isxdigit", "tolower", "toupper",
    ] {
        println!("cargo:rustc-link-arg-cdylib=--export={name}");
    }
}
