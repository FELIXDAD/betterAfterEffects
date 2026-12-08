//! Runs After Effects effect plug-ins (`.aex` / `.plugin`) for BAE in a
//! process of their own (docs/spec/aex-compat.md §2.4): a plug-in that
//! crashes or hangs takes only this process down.

pub mod host;
