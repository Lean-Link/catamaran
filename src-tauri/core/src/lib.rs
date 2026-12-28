//! Catamaran's file engine, without Tauri or a window: folder listings, drives, copy / move /
//! delete / rename, zip archives, search, folder synchronization, attributes, compare by content
//! and the F3 viewer's chunked reads.
//!
//! The app (`catamaran_lib`) wraps these in Tauri commands; the MCP server (`catamaran-mcp`, see
//! docs/mcp-server-design.md) calls them directly. Long operations take plain callbacks for
//! progress and name clashes plus a cancel flag (`file_ops::Job`), so either can drive them.

pub mod archive;
pub mod checksum;
pub mod codec;
pub mod columns;
pub mod comments;
pub mod control;
pub mod dirtree;
pub mod file_ops;
pub mod fs_ops;
pub mod ftp;
pub mod journal;
pub mod plan;
pub mod review;
pub mod share;
pub mod plugins;
pub mod launch;
pub mod logins;
pub mod mounts;
pub mod packers;
pub mod search;
pub mod op_extra;
pub mod oplog;
pub mod settings;
pub mod shortnames;
pub mod spacemap;
pub mod split;
pub mod sync;
pub mod tcimport;
pub mod tools;
pub mod viewer;
