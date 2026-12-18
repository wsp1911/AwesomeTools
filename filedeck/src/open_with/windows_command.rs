// Directory verbs can perform arbitrary operations. Recognize only an opening
// action with a single folder argument. Never run a registry command line.
pub(super) fn folder_executable<'a>(verb: &str, label: &str, command: &'a str) -> Option<&'a str> {
    let verb = verb.to_ascii_lowercase();
    let label = label.replace('&', "").to_ascii_lowercase();
    if !(verb.starts_with("open")
        || matches!(
            verb.as_str(),
            "vscode" | "vscode-insiders" | "cursor" | "vscodium"
        )
        || label.starts_with("open with ")
        || label.starts_with("open in ")
        || label.ends_with("中打开"))
    {
        return None;
    }
    let command = command.trim();
    let (exe, args) = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?
    } else {
        command.split_once(char::is_whitespace)?
    };
    let args = args.trim();
    let arg = args
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(args);
    if !matches!(arg, "%1" | "%L" | "%l" | "%V" | "%v") {
        return None;
    }

    // Accept only local, fully qualified executables, never relative commands
    // that could resolve in the directory being browsed.
    let bytes = exe.as_bytes();
    if !matches!(bytes, [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..]) {
        return None;
    }
    let file = exe.rsplit('\\').next()?.to_ascii_lowercase();
    if !file.ends_with(".exe")
        || matches!(
            file.as_str(),
            "filedeck.exe"
                | "cmd.exe"
                | "powershell.exe"
                | "pwsh.exe"
                | "wscript.exe"
                | "cscript.exe"
                | "rundll32.exe"
        )
    {
        return None;
    }
    Some(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_direct_folder_openers_and_background_verbs() {
        let code = r#"C:\Program Files\Code\Code.exe"#;
        assert_eq!(
            folder_executable("VSCode", "", &format!(r#""{code}" "%1""#)),
            Some(code)
        );
        assert_eq!(
            folder_executable("editor", "Open &with Editor", r"C:\Editor.exe %V"),
            Some(r"C:\Editor.exe")
        );
    }

    #[test]
    fn ignores_non_opening_verbs_scripts_and_ambiguous_arguments() {
        assert_eq!(folder_executable("erase", "Erase", r"C:\Tool.exe %1"), None);
        for command in [
            r#"C:\Tool.exe --delete "%1""#,
            r#"C:\Tool.exe "%1" && more"#,
            r"filedeck.exe %1",
            r"C:\FileDeck.exe %V",
            r"C:\Windows\System32\cmd.exe %1",
            r"C:\Run.cmd %1",
            r"editor.exe %1",
            r"\\server\share\Editor.exe %1",
        ] {
            assert_eq!(folder_executable("open", "", command), None, "{command}");
        }
    }
}
