// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Storage probe: the plugin the device test installs next to range-rings.
//!
//! `init` writes `probe/data.bin` in three parts (2.5 MiB, so more than one
//! part of the `storage` interface), reads it back and compares it, then
//! shows "storage ok" (or the error) as the text of the panel node `status`.

use dhruva_plugin_sdk::prelude::*;
use std::io::{Read, Write};

const PANEL: &str = "main";
const NAME: &str = "probe/data.bin";
/// Three writes: 1 MiB, 1 MiB and 512 KiB.
const SIZES: [usize; 3] = [1 << 20, 1 << 20, 512 << 10];

fn byte_at(i: usize) -> u8 {
    (i.wrapping_mul(31) % 251) as u8
}

fn probe() -> Result<(), String> {
    let total: usize = SIZES.iter().sum();
    let mut f = StorageFile::create(NAME).map_err(|e| format!("create: {e}"))?;
    let mut at = 0;
    for n in SIZES {
        let part: Vec<u8> = (at..at + n).map(byte_at).collect();
        f.write_all(&part).map_err(|e| format!("write: {e}"))?;
        at += n;
    }
    let mut f = StorageFile::open(NAME).map_err(|e| format!("open: {e}"))?;
    let mut back = Vec::new();
    f.read_to_end(&mut back).map_err(|e| format!("read: {e}"))?;
    if back.len() != total {
        return Err(format!("read {} bytes, wrote {total}", back.len()));
    }
    if let Some(i) = back.iter().enumerate().position(|(i, b)| *b != byte_at(i)) {
        return Err(format!("byte {i} came back wrong"));
    }
    Ok(())
}

fn show(text: String) {
    let tree = Node::new(
        "root",
        UiKind::Column,
        vec![Node::new(
            "status",
            UiKind::Text(UiText {
                text,
                style: TextStyle::Body,
            }),
            vec![],
        )],
    )
    .flatten();
    let _ = ui::set_panel(PANEL, &tree);
}

struct StorageProbe;

impl Guest for StorageProbe {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        show(match probe() {
            Ok(()) => "storage ok".to_string(),
            Err(e) => format!("storage failed: {e}"),
        });
        Ok(Offers {
            panels: vec![PanelInfo {
                id: PANEL.to_string(),
                title: "Storage probe".to_string(),
                menu: true,
            }],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}
    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown command {name}"))
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown job {name}"))
    }
}

dhruva_plugin_sdk::export_plugin!(StorageProbe);
