//! Labels that some applications put in the arguments of their processes.

use slothbar_core::sample::ProcessRole;

/// Programs built on Chromium, and the editors whose language servers are recognized. Only their
/// arguments are read. Names are in lower case and without `.exe`.
const PROGRAMS: &[&str] = &[
    "brave",
    "brave-browser",
    "chrome",
    "chromium",
    "chromium-browser",
    "code",
    "code - insiders",
    "code-insiders",
    "codium",
    "cursor",
    "discord",
    "electron",
    "figma",
    "google-chrome",
    "microsoft-edge",
    "ms-teams",
    "msedge",
    "msedgewebview2",
    "node",
    "notion",
    "obsidian",
    "opera",
    "postman",
    "signal",
    "signal-desktop",
    "slack",
    "spotify",
    "teams",
    "vivaldi",
    "vivaldi-bin",
    "vscodium",
    "windsurf",
];

/// Whether the arguments of this program are worth reading.
pub(in crate::process) fn is_known(executable: &str) -> bool {
    let name = executable.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    PROGRAMS.binary_search(&name).is_ok()
}

/// Finds the role in a command line.
///
/// `None` means that the program is not known to be part of an application, as for a script that
/// runs in `node`.
pub(in crate::process) fn from_arguments(executable: &str, arguments: &str) -> Option<ProcessRole> {
    // Editors that use the common language server library pass their own process id this way.
    if arguments.contains("--clientProcessId=") {
        return Some(ProcessRole::LanguageServer);
    }
    let name = executable.to_lowercase();
    if name.strip_suffix(".exe").unwrap_or(&name) == "node" {
        return None;
    }
    let Some((_, rest)) = arguments.split_once("--type=") else {
        return Some(ProcessRole::Main);
    };
    let kind = rest
        .split(|character: char| character.is_whitespace() || character == '"')
        .next()
        .unwrap_or_default();
    match kind {
        "renderer" if arguments.contains("--extension-process") => Some(ProcessRole::Extension),
        "renderer" => Some(ProcessRole::Renderer),
        "gpu-process" => Some(ProcessRole::Gpu),
        "crashpad-handler" => Some(ProcessRole::CrashHandler),
        "utility" | "ppapi" | "zygote" | "broker" => Some(ProcessRole::Utility),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_sorted_for_the_search() {
        assert!(PROGRAMS.is_sorted());
        assert!(is_known("Chrome.exe"));
        assert!(is_known("Code - Insiders.exe"));
        assert!(!is_known("powershell.exe"));
    }

    #[test]
    fn tells_browser_processes_apart() {
        let role = |arguments| from_arguments("chrome.exe", arguments);
        assert_eq!(
            role(r#""C:\Program Files\Google\Chrome\chrome.exe" --flag"#),
            Some(ProcessRole::Main)
        );
        assert_eq!(
            role("chrome.exe --type=renderer --lang=en"),
            Some(ProcessRole::Renderer)
        );
        assert_eq!(
            role("chrome.exe --type=renderer --extension-process --lang=en"),
            Some(ProcessRole::Extension)
        );
        assert_eq!(
            role("chrome.exe --type=gpu-process"),
            Some(ProcessRole::Gpu)
        );
        assert_eq!(
            role("chrome.exe --type=utility --utility-sub-type=network.mojom.NetworkService"),
            Some(ProcessRole::Utility)
        );
        assert_eq!(role("chrome.exe --type=something-new"), None);
    }

    #[test]
    fn tells_a_language_server_from_another_script() {
        assert_eq!(
            from_arguments("node.exe", "node server.js --node-ipc --clientProcessId=42"),
            Some(ProcessRole::LanguageServer)
        );
        assert_eq!(from_arguments("node", "node build.js"), None);
        assert_eq!(
            from_arguments("Code.exe", "Code.exe server.js --clientProcessId=42"),
            Some(ProcessRole::LanguageServer)
        );
    }
}
