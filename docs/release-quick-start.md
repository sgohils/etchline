# Etchline quick start

Extract the ZIP and keep its executable in a convenient directory. Run
`./etchline --help` from that directory on Linux or macOS, or
`.\etchline.exe --help` from PowerShell on Windows.

Verify the ZIP against the adjacent `.zip.sha256` file before extracting.
Use `sha256sum -c FILE.zip.sha256` on Linux, `shasum -a 256 -c FILE.zip.sha256`
on macOS, or `Get-FileHash -Algorithm SHA256 FILE.zip` in PowerShell and
compare the hex digest. `SHA256SUMS` covers the executable and this guide
inside the archive.

## Export a small board

Save the following as `board.json` in a writable directory.

```json
[
  {"op":"outline","min":[0,0],"max":[20,12]},
  {"op":"hole","id":"H1","at":[3,4],"diameter":1}
]
```

Run these from that directory. Use the absolute path to the unpacked
executable if it is elsewhere.

```sh
./etchline apply board.etch 0 board.json
./etchline inspect board.etch 1
./etchline export board.etch 1 artifacts --3mf --board-only
```

Use `--stl` or `--obj` for the other mesh formats. On Windows replace
`./etchline` with `.\etchline.exe`. All exports run offline.

## Connect a local MCP client

Configure a stdio server with the absolute launch command and three arguments.

```json
{
  "command": "/absolute/path/to/etchline",
  "args": ["mcp", "/writable/path/board.etch", "/writable/path/artifacts"]
}
```

Point to the unpacked `etchline.exe` on Windows and escape backslashes in JSON.
See [client setup](https://github.com/sgohils/etchline/blob/milestone/04-3d-exports-and-releases/docs/release-clients.md)
for Codex, Claude Code, Cursor, GitHub Copilot and Gemini CLI.
