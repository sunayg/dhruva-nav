// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The JIT probe: can this device make and run machine code? Some Android
//! builds forbid it; then plugins cannot run and the engine says so instead
//! of starting a host that would crash.

/// A module with one function, `f`, that returns 42.
const TINY_MODULE: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // header
    0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f, // type: () -> i32
    0x03, 0x02, 0x01, 0x00, // one function
    0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00, // export "f"
    0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x2a, 0x0b, // body: i32.const 42
];

/// Build an engine, compile a tiny module (which maps memory executable) and
/// run it. `Err` carries a one-line reason. A device that kills the process
/// for this shows up to the caller as a crash: run it in a throwaway process.
pub fn probe_jit() -> Result<(), String> {
    let engine = wasmtime::Engine::default();
    let module =
        wasmtime::Module::new(&engine, TINY_MODULE).map_err(|e| format!("cannot compile: {e}"))?;
    let mut store = wasmtime::Store::new(&engine, ());
    let instance = wasmtime::Instance::new(&mut store, &module, &[])
        .map_err(|e| format!("cannot start: {e}"))?;
    let f = instance
        .get_typed_func::<(), i32>(&mut store, "f")
        .map_err(|e| format!("no function: {e}"))?;
    match f.call(&mut store, ()) {
        Ok(42) => Ok(()),
        Ok(n) => Err(format!("the compiled code returned {n}, not 42")),
        Err(e) => Err(format!("cannot run: {e}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_jit_works_here() {
        super::probe_jit().expect("compile, make executable, run");
    }
}
