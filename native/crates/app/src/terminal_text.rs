//! terminalStrings.ts `formatMessageForTerminal`: the inverted ` * ` mark a terminal prints a notice with. It is
//! text, not a terminal: the test results' output and a task's echo are strings the port formats whether a
//! terminal will ever print them or not.

/// terminalStrings.ts `formatMessageForTerminal` with `excludeLeadingNewLine`: the inverted ` * ` mark, the message.
pub fn format_message_for_terminal(message: &str) -> String {
    format!("\x1b[0m\x1b[7m * \x1b[0m {message} \x1b[0m\n\r")
}

/// terminalStrings.ts `formatMessageForTerminal` with `loudFormatting`: a new line, the mark, the message on blue.
pub fn format_loud_message_for_terminal(message: &str) -> String {
    format!("\r\n\x1b[0m\x1b[7m * \x1b[0;104m {message} \x1b[0m\n\r")
}
