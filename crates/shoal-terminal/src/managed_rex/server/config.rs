//! Shoal's defaults for its dedicated server's `init.lua`.
use std::path::Path;

/// The configuration of the dedicated server of `state`: Rex resumes the
/// command an agent's wrapper reports, which carries the agent's restore in
/// its block, for an execution of this state directory only.
pub(super) fn init_lua(state: &Path) -> String {
    let prefix = shoal_core::workers::resume_here_prefix(state);
    let Some(words) = prefix
        .iter()
        .map(|word| word.to_str().map(lua_string))
        .collect::<Option<Vec<_>>>()
    else {
        return "-- Shoal's state directory is not UTF-8, so Rex resumes no agent.\n".to_owned();
    };
    format!(
        "rex.set(\"resume.trust.shoal\", {{\n  command = {{ {}, rex.match.uuid }},\n}})\n",
        words.join(", ")
    )
}

/// `text` as a Lua string literal.
fn lua_string(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => {
                literal.push('\\');
                literal.push(character);
            }
            character if character.is_ascii_control() => {
                literal.push_str(&format!("\\{:03}", character as u32));
            }
            character => literal.push(character),
        }
    }
    literal.push('"');
    literal
}

#[cfg(test)]
mod tests;
