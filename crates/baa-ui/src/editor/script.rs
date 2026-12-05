//! The only place script text is made. The page's functions are in `editor.js`; Rust calls
//! them by name, and every argument crosses as a JSON literal, never as script text.

use serde_json::Value;

pub(crate) const EDITOR_JS: &str = include_str!("editor.js");

/// `name` is always one of the shell's own constants, never user data.
pub(crate) fn call(name: &str, args: &[Value]) -> String {
    let args: Vec<String> = args.iter().map(Value::to_string).collect();
    format!("baaEd.{name}({})", args.join(","))
}

/// `null` when the functions are missing (a renderer that started over): the shell then
/// installs them again.
pub(crate) const STATE: &str = "window.baaEd ? baaEd.state() : null";

/// Falls back to the bare body, so a draft is never lost to a missing install.
pub(crate) const READ: &str =
    "window.baaEd ? baaEd.read() : (() => { const b = frames[0].document.body; return { html: b.innerHTML, text: b.innerText }; })()";

/// What a call carries, read back the way JavaScript would read its argument list.
#[cfg(test)]
pub(crate) fn args_of(script: &str, name: &str) -> Vec<Value> {
    let inner = script.strip_prefix(&format!("baaEd.{name}(")).and_then(|s| s.strip_suffix(')')).unwrap_or_else(|| panic!("not a {name} call: {script}"));
    serde_json::from_str(&format!("[{inner}]")).unwrap()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn user_text_stays_data() {
        let hostile = "a\"b'c`d</script><script>alert(1)</script>\\e\nf\r\u{2028}${x})//";
        let script = call("link", &[json!(hostile), json!(hostile)]);
        assert_eq!(args_of(&script, "link"), [json!(hostile), json!(hostile)]);
        assert!(!script.contains('\n') && !script.contains('\r'), "one line: {script}");
        let quotes = script.matches('"').count() - script.matches("\\\"").count();
        assert_eq!(quotes, 4, "two string literals, each closed where it opened: {script}");
    }
}
