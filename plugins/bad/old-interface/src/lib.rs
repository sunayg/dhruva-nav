// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: built against `dhruva:plugin@0.0.9`, an older interface
//! version than the host's. It does not use the SDK. The host must refuse it
//! at load with "Rebuild this plugin for this Dhruva": no crash, no strike.

wit_bindgen::generate!({
    world: "plugin",
    path: "wit",
});

struct Old;

impl exports::dhruva::plugin::guest::Guest for Old {
    fn init() -> Result<(), String> {
        dhruva::plugin::log::log("hello from the old interface");
        Ok(())
    }
}

export!(Old);
