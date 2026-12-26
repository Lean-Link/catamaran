//! The setup assistant's last page (src/setupdialog.js): where the MCP server program is.

use serde::Serialize;

#[derive(Serialize)]
pub struct McpProgram {
    /// Full path of `catamaran-mcp` next to this program.
    pub path: String,
    /// Whether a file is there.
    pub exists: bool,
}

/// The `catamaran-mcp` program that belongs to this Catamaran: the one in the same folder.
/// Only looks; starts nothing.
#[tauri::command]
pub fn mcp_program() -> Result<McpProgram, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("This program has no folder")?;
    let path = dir.join(format!("catamaran-mcp{}", std::env::consts::EXE_SUFFIX));
    Ok(McpProgram { exists: path.is_file(), path: path.display().to_string() })
}
