//! Calls catamaran-mcp's tools from the command line, as an MCP client would, over one
//! connection (so Catamaran asks its user once). For trying the server by hand:
//!
//! ```text
//! cargo run -p catamaran-mcp --example call -- app_status {} ui_find '{"query":"status bar"}'
//! ```
//!
//! Arguments: pairs of tool name and JSON arguments. `--server <exe>` picks the server (default:
//! catamaran-mcp next to this example's folder); anything after `--` goes to the server.

use rmcp::model::CallToolRequestParams;
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};
use rmcp::ServiceExt;
use serde_json::{Map, Value};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut server = std::env::current_exe()?.parent().and_then(|d| d.parent()).map(|d| d.join("catamaran-mcp.exe")).unwrap();
    let mut server_args = Vec::new();
    if let Some(i) = args.iter().position(|a| a == "--") {
        server_args = args.split_off(i + 1);
        args.pop();
    }
    if let Some(i) = args.iter().position(|a| a == "--server") {
        server = args.remove(i + 1).into();
        args.remove(i);
    }
    let cmd = tokio::process::Command::new(&server).configure(|c| {
        c.args(&server_args);
    });
    let client = ().serve(TokioChildProcess::new(cmd)?).await?;
    for pair in args.chunks(2) {
        let tool = pair[0].clone();
        let arguments: Map<String, Value> = serde_json::from_str(pair.get(1).map(String::as_str).unwrap_or("{}"))?;
        let result = client.call_tool(CallToolRequestParams::new(tool.clone()).with_arguments(arguments)).await?;
        let flag = if result.is_error == Some(true) { " (error)" } else { "" };
        println!("== {tool}{flag}\n{}", serde_json::to_string_pretty(&result.structured_content.unwrap_or(Value::Null))?);
    }
    client.cancel().await.ok();
    Ok(())
}
