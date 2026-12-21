# MCP client setup

Extract the archive, then substitute the absolute executable, project, and artifact paths below. Use the `etchline.exe` pathname on Windows. Escape backslashes in JSON or use forward slashes. The project parent directory must already exist and be writable. Use the quick-start example to create revision 1, then call `export` with `{"format":"3mf","revision":1,"board_only":true}`.

The server advertises six compact tool schemas by default. Call `inspect` with `{"topic":"quickstart"}` to get started or look up a schema such as `{"topic":"edit:place"}`. Append `--full-schema` to the server arguments if your client needs the nested apply and import schemas in `tools/list`.

If discovery works but a board request fails, check the server's absolute project path and call `tx` with `{"action":"status"}`. Use its revision in your inspect or export request. A missing project reports revision 0.

For direct integrations, see the [versioned client contract](client-contract.md) and its runnable Python examples.

## Codex CLI

```sh
codex mcp add etchline -- /absolute/bin/etchline mcp /work/board.etch /work/artifacts
codex mcp get etchline
```

Restart the client if it is already open and use `/mcp` to inspect the server. [Codex MCP documentation](https://learn.chatgpt.com/docs/extend/mcp?surface=cli)

## Claude Code

Run inside the project directory.

```sh
claude mcp add --transport stdio --scope project etchline -- /absolute/bin/etchline mcp /work/board.etch /work/artifacts
claude mcp list
```

Approve the project server when prompted and check its status with `/mcp`. [Claude Code MCP documentation](https://code.claude.com/docs/en/mcp)

## Cursor

Add the server to `.cursor/mcp.json` in the project.

```json
{
  "mcpServers": {
    "etchline": {
      "command": "/absolute/bin/etchline",
      "args": ["mcp", "/work/board.etch", "/work/artifacts"]
    }
  }
}
```

Open MCP settings to enable the server and confirm the tool list. [Cursor MCP setup](https://cursor.com/guides/coding-agent-mcp)

## GitHub Copilot in VS Code

Add a local command server in the Chat Customizations editor under MCP Servers. Use the absolute executable followed by the three arguments. For an editor-managed workspace configuration, place this in `.vscode/mcp.json` and start the server from the MCP server list.

```json
{
  "servers": {
    "etchline": {
      "type": "stdio",
      "command": "/absolute/bin/etchline",
      "args": ["mcp", "/work/board.etch", "/work/artifacts"]
    }
  }
}
```

For a portable Copilot harness configuration, use `.mcp.json` with the `mcpServers` object shown in the Cursor example and add `"type":"stdio"` to the entry. [VS Code and Copilot MCP setup](https://code.visualstudio.com/docs/agent-customization/mcp-servers), [MCP configuration reference](https://code.visualstudio.com/docs/agents/reference/mcp-configuration)

Copilot CLI can read the same portable workspace file. Run `copilot mcp get etchline` from the trusted workspace to verify registration. [GitHub Copilot CLI MCP setup](https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-mcp-servers)

## Gemini CLI

Run inside the project directory.

```sh
gemini mcp add --scope project --transport stdio etchline /absolute/bin/etchline mcp /work/board.etch /work/artifacts
gemini mcp list
```

The local project config is `.gemini/settings.json`. Use `/mcp` to confirm discovery in an interactive session. [Gemini CLI MCP documentation](https://geminicli.com/docs/tools/mcp-server/)

## Installation verification

Milestone 6 verified Codex discovery separately from execution. Codex app-server returned all six tools, called `inspect` for `edit:place`, and called `export` to write and verify a revision 2 USB-to-UART STL. Claude Code and Gemini CLI reported `Connected`. Copilot CLI reported its local workspace server `Enabled`. Their headless attempts stopped at authentication before calling the tool. [Milestone 6 reproduction and client results](agent-efficiency.md)

### Milestone 4 archive checks

The local tests pointed each client at an executable unpacked from a Windows archive. Project files and approvals for the smoke checks were kept under `.dev/m4-clients`.

| Client | Result |
| --- | --- |
| Codex CLI 0.174.0 | Discovered all six tools and called `export` against USB-to-UART revision 2 through app-server. The test passed against the unpacked CI Windows MSVC and local Windows GNU binaries. |
| Claude Code 2.1.337 | Registered the project-scoped server and reported `Connected` in `mcp list` with an explicit per-run approval for Etchline. An agent-driven tool call was outside this check. |
| Gemini CLI 0.72.0 | Registered the project-scoped server and reported `Connected` in `mcp list` in the trusted scratch workspace. An agent-driven tool call was outside this check. |
| GitHub Copilot CLI 1.0.121 | Loaded the trusted workspace configuration and reported the stdio entry enabled. This verified registration. Client-side tool execution and the VS Code Copilot surface were outside this check. |
| Cursor | Cursor was unavailable on the verification host. |

To reproduce the Codex integration test in PowerShell, point `ETCHLINE_CODEX` at the native Codex executable, `ETCHLINE_UNPACKED_BIN` at the unpacked Etchline executable, and `ETCHLINE_PROTOTYPE_PROJECT` at the retained revision 2 project's absolute path. Set `ETCHLINE_CODEX_DEMO_DIR` to a writable absolute directory for the smoke export.

```powershell
cargo test --locked --test codex_client -- --ignored --nocapture
```
