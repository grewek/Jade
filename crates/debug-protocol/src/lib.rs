//! Wire protocol of Jade's debug socket: newline-delimited JSON. A client sends
//! [`Request`]s; the app answers each with a [`Message::Response`] carrying the
//! same `req` id and pushes [`Message::Event`]s to subscribed clients. No GPUI
//! dependency, so the app, test harness and CLI clients share these types.

// Test functions are long scripts; the rule stays for shipped code.
#![cfg_attr(test, allow(clippy::too_many_lines))]

pub mod base64;
mod syntax;

mod answer;
mod command;
mod facts;
mod frames;
mod input;
mod limits;
mod message;

pub use answer::*;
pub use command::*;
pub use facts::*;
pub use frames::*;
pub use input::*;
pub use limits::*;
pub use message::*;
pub use syntax::numbers;

#[cfg(test)]
mod tests;
