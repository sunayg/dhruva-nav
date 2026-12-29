// SPDX-License-Identifier: Apache-2.0 OR MIT
//! What rule 7 rests on: how Wasmtime links one API version to another.
//! From 1.0 a plugin built for an earlier minor runs on a later host, and one
//! built for a later minor runs if it uses nothing new. While the major is 0
//! a different minor never links.

use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Store};

/// A host with `t:api/host` at `version`, offering `funcs`; does a component
/// that imports `used` from it at `wanted` link?
fn links(version: &str, funcs: &[&str], wanted: &str, used: &[&str]) -> bool {
    let engine = Engine::default();
    let imports: String = used
        .iter()
        .map(|f| format!("(export \"{f}\" (func))"))
        .collect();
    let wat = format!("(component (import \"t:api/host@{wanted}\" (instance {imports})))");
    let component = Component::new(&engine, wat::parse_str(wat).unwrap()).unwrap();
    let mut linker = Linker::<()>::new(&engine);
    let mut host = linker.instance(&format!("t:api/host@{version}")).unwrap();
    for f in funcs {
        host.func_wrap(f, |_, ()| Ok(())).unwrap();
    }
    linker
        .instantiate(&mut Store::new(&engine, ()), &component)
        .is_ok()
}

#[test]
fn a_1_0_plugin_loads_on_a_1_1_host() {
    assert!(links("1.1.0", &["f", "g"], "1.0.0", &["f"]));
}

#[test]
fn a_1_1_plugin_that_uses_nothing_new_loads_on_1_0() {
    assert!(links("1.0.0", &["f"], "1.1.0", &["f"]));
}

#[test]
fn one_that_uses_a_new_function_is_refused() {
    assert!(!links("1.0.0", &["f"], "1.1.0", &["f", "g"]));
}

#[test]
fn before_1_0_another_minor_is_refused() {
    assert!(!links("0.2.0", &["f"], "0.1.0", &["f"]));
    assert!(!links("0.1.0", &["f"], "0.2.0", &["f"]));
}
