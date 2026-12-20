//! FileSync shared Rust operation kernel.
//! Rust hosts use typed APIs; Go consumes the stable fc_* C ABI; Android uses JNI.
#[cfg(feature = "yl_table_core")]
pub mod yl_table_core;
#[cfg(all(feature = "client_core", not(target_arch = "wasm32")))]
pub mod client_core;

#[cfg(not(target_arch = "wasm32"))]
pub mod file_core;
#[cfg(not(target_arch = "wasm32"))]
pub mod text_merge;
#[cfg(not(target_arch = "wasm32"))]
pub mod net_core;
#[cfg(not(target_arch = "wasm32"))]
mod sys_info;

#[cfg(not(target_arch = "wasm32"))]
pub use file_core::file;
#[cfg(not(target_arch = "wasm32"))]
pub use file_core::file_ops::*;
#[cfg(not(target_arch = "wasm32"))]
pub use file_core::receiver;
#[cfg(not(target_arch = "wasm32"))]
pub use file_core::receiver_ffi::*;
#[cfg(all(feature = "upload", not(target_arch = "wasm32")))]
pub use net_core::upload;
#[cfg(windows)]
pub use net_core::windows_tunnel;
#[cfg(not(target_arch = "wasm32"))]
pub use net_core::{mesh, node_selection, upload_planner};
