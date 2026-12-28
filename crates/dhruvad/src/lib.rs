// SPDX-License-Identifier: GPL-3.0-or-later

//! Dhruva's MCP server. A library only so that its tests can run the server
//! for other devices on a listener of their own; the program is `dhruvad`.

mod guard;
pub mod mcp;
mod net;
pub mod out;
mod pace;
pub mod serve;
