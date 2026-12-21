use crate::{COMMANDS, command_usage, invalid_option, takes_project};
use etchline::model::Result;
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;

const GLOBAL_OPTIONS: &[&str] = &[
    "--artifact-dir",
    "--catalog",
    "--commands",
    "--completion",
    "--help",
    "--json-errors",
    "--expect-member",
    "--publish-dir",
    "--replace-publication",
    "--version",
    "-h",
];

const BASH: &str = r#"_etchline_complete() {
    local current="${COMP_WORDS[COMP_CWORD]}" candidate
    COMPREPLY=()
    while IFS= read -r candidate; do
        COMPREPLY+=("$candidate")
    done < <(command etchline --complete "$current" "${COMP_WORDS[@]:1:COMP_CWORD-1}")
    if (( ${#COMPREPLY[@]} == 0 )); then
        compopt -o filenames 2>/dev/null || :
        while IFS= read -r candidate; do
            COMPREPLY+=("$candidate")
        done < <(compgen -f -- "$current")
    fi
}
complete -o default -F _etchline_complete etchline
"#;

const ZSH: &str = r#"_etchline_complete() {
    local -a candidates
    local prefix="${words[CURRENT]}"
    candidates=("${(@f)$(command etchline --complete "$prefix" "${(@)words[2,CURRENT-1]}")}")
    if [[ -n "${candidates[1]}" ]]; then
        compadd -a candidates
    else
        _files
    fi
}
compdef _etchline_complete etchline
"#;

pub(super) fn write_script(shell: &str, mut output: impl Write) -> Result<()> {
    let script = match shell {
        "bash" => BASH,
        "zsh" => ZSH,
        _ => return Err(invalid_option(shell).into()),
    };
    output.write_all(script.as_bytes())?;
    Ok(())
}

pub(super) fn write_candidates(
    prefix: &OsStr,
    mut words: &[OsString],
    mut output: impl Write,
) -> Result<()> {
    let Some(prefix) = prefix.to_str() else {
        return Ok(());
    };
    while let [flag, remaining @ ..] = words {
        match flag.to_str() {
            Some("--json-errors" | "--replace-publication") => words = remaining,
            Some("--artifact-dir" | "--catalog" | "--publish-dir" | "--expect-member")
                if !remaining.is_empty() =>
            {
                words = &remaining[1..]
            }
            _ => break,
        }
    }
    let command = words.first().and_then(|word| word.to_str());
    let last = words.last().and_then(|word| word.to_str());
    let candidates: BTreeSet<&str> = match (command, last) {
        (
            _,
            Some(
                "--" | "--artifact-dir" | "--catalog" | "--workspace" | "--publish-dir"
                | "--expect-member",
            ),
        ) => BTreeSet::new(),
        (Some("--completion"), _) => ["bash", "zsh"].into(),
        (Some("export"), Some("--kicad-version")) => ["legacy", "modern"].into(),
        (Some("export"), Some("--side")) => ["bottom", "top"].into(),
        (Some("render"), Some("--preset")) => ["draft", "high", "standard"].into(),
        (Some("help"), _) if words.len() == 1 => {
            COMMANDS.iter().copied().chain(["release"]).collect()
        }
        (None, _) if prefix.starts_with('-') => GLOBAL_OPTIONS.iter().copied().collect(),
        (None, _) => COMMANDS.iter().copied().collect(),
        (Some(command), _) if prefix.starts_with('-') && COMMANDS.contains(&command) => {
            command_usage(command)
                .flat_map(|line| line.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-')))
                .filter(|token| token.starts_with("--") && token.len() > 2)
                .chain(["--help"])
                .chain(takes_project(command).then_some("--workspace"))
                .collect()
        }
        _ => BTreeSet::new(),
    };
    for candidate in candidates
        .into_iter()
        .filter(|word| word.starts_with(prefix))
    {
        writeln!(output, "{candidate}")?;
    }
    Ok(())
}
