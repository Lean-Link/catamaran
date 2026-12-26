//! `catamaran-mcp`: an MCP server (stdio) for Catamaran. See docs/mcp-server-design.md.
//!
//! Register it with an MCP client, for example:
//!
//! ```text
//! claude mcp add catamaran -- C:\path\to\catamaran-mcp.exe
//! ```

mod files;
mod keys;
mod link;
mod model;
mod roots;
mod server;
mod store;

use rmcp::ServiceExt;
use std::path::PathBuf;

const HELP: &str = "\
catamaran-mcp: MCP server (stdio) for Catamaran

Lets an AI client find things in Catamaran, change its options, layout, colours, fonts, button
bars and shortcuts, open folders in its panels and run its commands. While Catamaran runs it
works through the running window (which asks its user once); while it is closed, option and
shortcut changes go into its settings file.

It also offers file tools that work without the window (list, search, read, compare, copy,
move, delete to the Recycle Bin, zip, synchronize), only inside the allowed folders.

Options:
  --root <dir>          a folder the file tools may use (repeat for more); without it the
                        client's MCP roots are used, and with neither the file tools are off
  --read-only           only the tools that read
  --no-app-tools        leave out the tools that control Catamaran's window and settings
  --no-file-tools       leave out the file tools
  --allow-permanent-delete
                        let delete take permanent: true (otherwise: Recycle Bin only)
  --max-entries <n>     cap for listings, search hits and result rows (default 2000)
  --app <exe>           catamaran.exe to start with app_open (default: next to this program)
  --config-dir <dir>    Catamaran's config folder (default: %APPDATA%\\com.leanlink.catamaran)
  --pipe <name>         control pipe (default: \\\\.\\pipe\\catamaran-control-<user>;
                        on macOS and Linux the path of Catamaran's control socket)
  --client-name <text>  how Catamaran's permission question names this client
  --help                this text
";

/// A path from the command line with the platform's separators, so the paths the tools report
/// don't mix `/` and `\` ("C:/x/config" + "settings.toml").
fn native(arg: String) -> PathBuf {
    PathBuf::from(arg.replace('/', std::path::MAIN_SEPARATOR_STR))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut read_only = false;
    let mut roots: Vec<String> = Vec::new();
    let (mut app_tools, mut file_tools, mut allow_permanent_delete) = (true, true, false);
    let mut max_entries = 2000usize;
    let mut app_path = None;
    let mut config_dir = catamaran_core::settings::default_config_dir();
    let mut pipe = catamaran_core::control::pipe_name();
    let mut client = "an AI assistant (catamaran-mcp)".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--read-only" => read_only = true,
            "--root" => roots.push(value("--root")?),
            "--no-app-tools" => app_tools = false,
            "--no-file-tools" => file_tools = false,
            "--allow-permanent-delete" => allow_permanent_delete = true,
            "--max-entries" => {
                max_entries = value("--max-entries")?.parse().map_err(|_| "--max-entries needs a number")?;
                max_entries = max_entries.max(1);
            }
            "--app" => app_path = Some(native(value("--app")?)),
            "--config-dir" => config_dir = Some(native(value("--config-dir")?)),
            "--pipe" => pipe = value("--pipe")?,
            "--client-name" => client = value("--client-name")?,
            "--help" | "-h" => {
                print!("{HELP}");
                return Ok(());
            }
            other => return Err(format!("unknown option {other} (see --help)").into()),
        }
    }

    let roots = roots::Roots::fixed(&roots)?;
    // Renamed from DualPane: before the app's first start under the new name, its settings are
    // still in the old folder (only the default folder is ever filled).
    if let Some(dir) = &config_dir {
        catamaran_core::settings::adopt_previous_config(dir);
    }

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async move {
        let store = store::Store::new(link::Link::new(pipe, client), config_dir);
        let config = server::Config { read_only, app_path, app_tools, file_tools, allow_permanent_delete, max_entries };
        let server = server::Catamaran::new(store, config, roots);
        let service = server.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        Ok(())
    })
}
