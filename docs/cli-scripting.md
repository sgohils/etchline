# Etchline CLI scripting

For descriptor-backed projects and relocatable publication groups, see [Etchline workspaces](workspaces.md).

Run `etchline help import` or `etchline export --help` for command-specific syntax. Use `etchline help release` for fabrication release and verification commands, and `etchline --commands` to read the command inventory as JSON.

## Project and artifact paths

Quote paths that contain spaces. On Windows, use normal native paths or forward-slash paths accepted by Windows. A `--` immediately after the command marks the next argument as the literal project path.

```sh
etchline tx -- "--review-board.etch" status
```

Choose one artifact directory with the leading `--artifact-dir DIRECTORY` option or with a command's positional artifact argument. Etchline accepts OS-native paths for projects, artifact directories, catalogs, import sources, request files, and replay transcripts. JSON option values remain UTF-8.

Artifact references with UTF-8 paths are JSON strings. For other paths, the reference is an object with `encoding` and `units`. On Unix, `unix-bytes` contains the original pathname bytes. On Windows, `windows-wide` contains 16-bit code units.

## Redirected output and errors

Put `--json-errors` first to get structured diagnostics on standard error. Successful tool output goes to standard output. Check the process exit status before consuming output. A closed output pipe produces a `broken_pipe` diagnostic and exit status 1.

This example applies two revisions to the same project, then exports the second revision and saves its JSON reply.

```sh etchline-verify
mkdir -p "Review files"
printf '%s\n' '[{"op":"outline","min":[0,0],"max":[20,12]}]' > "Review files/outline.json"
etchline --json-errors apply -- "Review files/board.etch" 0 "Review files/outline.json" > "Review files/first-edit.json"
printf '%s\n' '[{"op":"outline","min":[0,0],"max":[25,12]}]' > "Review files/outline.json"
etchline --json-errors apply -- "Review files/board.etch" 1 "Review files/outline.json" > "Review files/second-edit.json"
etchline --json-errors --artifact-dir "Review files/outputs" export "Review files/board.etch" 2 --svg > "Review files/export.json"
test -s "Review files/outputs/board-r2.svg"
test -s "Review files/export.json"
```

## Shell completion

Load the script for the running shell. In Zsh, initialize completion with `compinit` first.

```sh
# Bash
source <(etchline --completion bash)
# Zsh
autoload -Uz compinit
compinit
source <(etchline --completion zsh)
```
