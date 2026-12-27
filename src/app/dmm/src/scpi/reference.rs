// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The command reference in `docs/scpi.md`, written from the tables themselves: a table for each subsystem of each
//! language, every command with its parameters and what it does. A test keeps the document in step with the code.

use super::exec::{Executor, Handler};
use super::model::Language;
use super::tree::Table;

/// Where the generated part of `docs/scpi.md` begins and ends.
pub const BEGIN: &str =
    "<!-- generated from the command tables (src/app/dmm/src/scpi/reference.rs): edit those, not this -->";
pub const END: &str = "<!-- end of the generated reference -->";

/// The subsystem a pattern is listed under: its first node (`[SENSe:]` ones under SENSe), the common commands
/// together.
fn subsystem(pattern: &str) -> String {
    if pattern.starts_with('*') {
        return "IEEE 488.2 common commands".into();
    }
    let p = pattern.trim_start_matches('[');
    p.split([':', ']']).next().unwrap_or(p).to_string()
}

/// Markdown table text: pipes escaped.
fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

fn table_md(t: &Table<Handler>) -> String {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut rows: Vec<(String, String, String)> = t
        .entries()
        .iter()
        .map(|e| {
            let p = e.pattern.text();
            let forms = match (e.set.is_some(), e.query.is_some()) {
                (true, true) => format!("`{p}`, `{p}?`"),
                (false, true) => format!("`{p}?`"),
                _ => format!("`{p}`"),
            };
            let params = if e.params.is_empty() { String::new() } else { format!("`{}`", e.params) };
            (
                subsystem(p),
                format!("| {} | {} | {} |", cell(&forms), cell(&params), cell(&e.help)),
                p.to_ascii_uppercase(),
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        let common = |s: &str| !s.starts_with("IEEE");
        (common(&a.0), &a.0, &a.2).cmp(&(common(&b.0), &b.0, &b.2))
    });
    for (g, row, _) in rows {
        match groups.last_mut() {
            Some((name, v)) if *name == g => v.push(row),
            _ => groups.push((g, vec![row])),
        }
    }
    let mut out = String::new();
    for (g, rows) in groups {
        out.push_str(&format!("\n#### {g}\n\n| Command | Parameters | What it does |\n|---|---|---|\n"));
        for r in rows {
            out.push_str(&r);
            out.push('\n');
        }
    }
    out
}

/// The generated part of the document.
pub fn markdown() -> String {
    let exec = Executor::new(Language::Truevolt);
    let mut out = String::new();
    out.push_str(BEGIN);
    out.push('\n');
    for (lang, title) in [(Language::Truevolt, "Keysight Truevolt (the default)"), (Language::Hp34401a, "HP 34401A")] {
        let t = exec.table(lang);
        out.push_str(&format!("\n### {title}\n\n{} commands.\n", t.entries().len()));
        out.push_str(&table_md(t));
    }
    out.push('\n');
    out.push_str(END);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `docs/scpi.md` carries the reference the tables give: a changed command shows here first.
    /// `OPEN_DM_WRITE_DOCS=1 cargo test` writes it.
    #[test]
    fn the_command_reference_in_the_docs_is_current() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/scpi.md");
        let doc = std::fs::read_to_string(&path).expect("docs/scpi.md");
        let (Some(b), Some(e)) = (doc.find(BEGIN), doc.find(END)) else {
            panic!("docs/scpi.md has no generated part between its markers");
        };
        let now = &doc[b..e + END.len()];
        let want = markdown();
        if now != want {
            if std::env::var("OPEN_DM_WRITE_DOCS").is_ok_and(|v| v == "1") {
                let new = format!("{}{want}{}", &doc[..b], &doc[e + END.len()..]);
                std::fs::write(&path, new).expect("write docs/scpi.md");
            } else {
                panic!("docs/scpi.md's command reference is out of date: OPEN_DM_WRITE_DOCS=1 cargo test writes it");
            }
        }
    }

    #[test]
    fn subsystems() {
        assert_eq!(subsystem("*IDN"), "IEEE 488.2 common commands");
        assert_eq!(subsystem("[SENSe:]VOLTage[:DC]:RANGe"), "SENSe");
        assert_eq!(subsystem("CALCulate:AVERage[:STATe]"), "CALCulate");
        assert_eq!(subsystem("R"), "R");
    }
}
