//! AF-R28-MCP-GRANT-001: the one approved project-owned local MCP server.
//! The library entrypoint enforces the fixed stdio-only protocol and data tools.

#![forbid(unsafe_code)]

fn main() {
    if let Err(failure) = af_composition::mcp_local::run_fixed_server_stdio() {
        eprintln!("{}: {}", failure.code(), failure.message());
        std::process::exit(1);
    }
}
