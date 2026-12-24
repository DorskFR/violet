//! The violet server: ingest pipeline, file operations with undo, HTTP API and CLI plumbing.

pub mod account;
pub mod activity;
pub mod app;
pub mod auth;
#[cfg(test)]
mod bindings;
pub mod cache;
pub mod change;
pub mod connectors;
pub mod documents;
pub mod error;
pub mod extract;
pub mod http;
pub mod inbox;
pub mod login;
pub mod mail;
pub mod migrate;
pub mod passkeys;
pub mod pipeline;
pub mod scan;
pub mod server;
pub mod status;
pub mod users;
pub mod watcher;

pub use app::{App, Models, Reindexed};
pub use error::{Error, Result};
pub use server::Server;
