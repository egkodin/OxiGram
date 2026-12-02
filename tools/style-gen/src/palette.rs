//! Parses tdesktop's `colors.palette` and emits it as Rust.
//!
//! Each line is `name: value [| fallback]; // comment`, where `value` is
//! `#rrggbb`, `#rrggbbaa` or the name of an earlier color. `fallback` names the
//! color a theme without this entry uses; the default palette ignores it.
//!
//! Themes (`.tdesktop-theme` colors) use the same syntax and set any subset;
//! the rest come from their fallback when the theme set it, else the default.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use anyhow::{Context as _, anyhow, bail, ensure};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rgba([u8; 4]);

#[derive(Debug)]
enum Value {
    Color(Rgba),
    Reference(String),
}

#[derive(Debug)]
struct Entry {
    name: String,
    value: Value,
    fallback: Option<String>,
    comment: String,
}

/// A bundled theme emitted as another `Palette` constant.
#[derive(Debug)]
pub(crate) struct Theme<'a> {
    /// The constant's name, such as `NIGHT`.
    pub name: &'a str,
    pub doc: &'a str,
    /// The theme's `colors.tdesktop-theme`.
    pub source: &'a str,
}

#[derive(Debug)]
pub(crate) struct Generated {
    pub(crate) ids: String,
    pub(crate) colors: String,
}

/// Generates the typed color identifiers and the bundled themes' color table.
pub(crate) fn generate(
    source: &str,
    themes: &[Theme<'_>],
    provenance: &str,
) -> anyhow::Result<Generated> {
    let entries = parse(source)?;
    let defaults = resolve(&entries)?;
    let mut palettes = Vec::with_capacity(themes.len() + 1);
    for theme in themes {
        let colors = theme_colors(&entries, &defaults, theme.source)
            .with_context(|| format!("theme {}", theme.name))?;
        palettes.push((theme.name, theme.doc, colors));
    }
    palettes.insert(0, ("DEFAULT", "The default (day) palette.", defaults));
    emit(&entries, &palettes, provenance)
}

/// The palette under a theme, as `palette::finalize` computes it: the
/// theme's colors, references to colors the theme set earlier, then each
/// unset color from its fallback if the theme set that, else the default.
fn theme_colors<'a>(
    entries: &'a [Entry],
    defaults: &HashMap<&'a str, Rgba>,
    source: &str,
) -> anyhow::Result<HashMap<&'a str, Rgba>> {
    let mut loaded: HashMap<String, Rgba> = HashMap::new();
    for entry in parse(source)? {
        if !defaults.contains_key(entry.name.as_str()) {
            continue;
        }
        let color = match &entry.value {
            Value::Color(color) => Some(*color),
            Value::Reference(target) => loaded.get(target).copied(),
        };
        if let Some(color) = color {
            loaded.insert(entry.name, color);
        }
    }
    for entry in entries {
        if loaded.contains_key(&entry.name) {
            continue;
        }
        // A copy (`a: b;`) falls back to what it copies (`colorFallbackName`).
        let fallback = match &entry.value {
            Value::Reference(target) => Some(target),
            Value::Color(_) => entry.fallback.as_ref(),
        };
        if let Some(color) = fallback.and_then(|name| loaded.get(name)) {
            loaded.insert(entry.name.clone(), *color);
        }
    }
    entries
        .iter()
        .map(|entry| {
            let color = loaded
                .get(&entry.name)
                .or_else(|| defaults.get(entry.name.as_str()))
                .ok_or_else(|| anyhow!("`{}` was not resolved", entry.name))?;
            Ok((entry.name.as_str(), *color))
        })
        .collect()
}

/// The color names, in palette order; style files refer to them.
pub(crate) fn names(source: &str) -> anyhow::Result<Vec<String>> {
    Ok(parse(source)?.into_iter().map(|entry| entry.name).collect())
}

fn parse(source: &str) -> anyhow::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let entry = parse_entry(line).with_context(|| format!("line {}: {line}", index + 1))?;
        entries.push(entry);
    }
    Ok(entries)
}

fn parse_entry(line: &str) -> anyhow::Result<Entry> {
    let (definition, comment) = line.split_once("//").unwrap_or((line, ""));
    let definition = definition
        .trim()
        .strip_suffix(';')
        .ok_or_else(|| anyhow!("missing `;`"))?;
    let (name, value) = definition
        .split_once(':')
        .ok_or_else(|| anyhow!("missing `:`"))?;
    let name = name.trim();
    ensure!(is_identifier(name), "invalid color name `{name}`");
    // The fallback after `|` only matters to themes that omit this color.
    let (value, fallback) = match value.split_once('|') {
        Some((value, fallback)) => (value.trim(), Some(fallback.trim().to_owned())),
        None => (value.trim(), None),
    };
    let value = match value.strip_prefix('#') {
        Some(hex) => Value::Color(parse_hex(hex)?),
        None if is_identifier(value) => Value::Reference(value.to_owned()),
        None => bail!("invalid value `{value}`"),
    };
    Ok(Entry {
        name: name.to_owned(),
        value,
        fallback,
        comment: comment.trim().to_owned(),
    })
}

fn parse_hex(hex: &str) -> anyhow::Result<Rgba> {
    ensure!(
        matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid color `#{hex}`"
    );
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16);
    let alpha = if hex.len() == 8 { channel(6)? } else { 0xff };
    Ok(Rgba([channel(0)?, channel(2)?, channel(4)?, alpha]))
}

fn is_identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Resolves references. tdesktop only refers to colors defined earlier.
fn resolve(entries: &[Entry]) -> anyhow::Result<HashMap<&str, Rgba>> {
    let mut colors = HashMap::with_capacity(entries.len());
    for entry in entries {
        let color = match &entry.value {
            Value::Color(color) => *color,
            Value::Reference(target) => *colors
                .get(target.as_str())
                .ok_or_else(|| anyhow!("`{}` refers to undefined `{target}`", entry.name))?,
        };
        ensure!(
            colors.insert(entry.name.as_str(), color).is_none(),
            "`{}` is defined twice",
            entry.name
        );
    }
    Ok(colors)
}

type Preset<'a, 'b> = (&'a str, &'a str, HashMap<&'b str, Rgba>);

fn emit(
    entries: &[Entry],
    palettes: &[Preset<'_, '_>],
    provenance: &str,
) -> anyhow::Result<Generated> {
    let header = format!(
        "// @generated by tools/style-gen from {provenance}.\n\
         // Derived from Telegram Desktop (GPLv3); see NOTICE.md. Do not edit.\n\n"
    );
    let mut ids = header.clone();
    writeln!(
        ids,
        "/// Names a theme color. The order matches the color table."
    )?;
    writeln!(ids, "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]")?;
    writeln!(ids, "pub enum ColorId {{")?;
    let mut variants = HashSet::new();
    for entry in entries {
        let name = crate::style::emit::pascal_case(&entry.name);
        ensure!(variants.insert(name.clone()), "two colors map to `{name}`");
        if !entry.comment.is_empty() {
            writeln!(ids, "    /// {}", entry.comment)?;
        }
        if let Value::Reference(target) = &entry.value {
            writeln!(ids, "    /// Same as `{target}` by default.")?;
        }
        writeln!(ids, "    {name},")?;
    }
    writeln!(ids, "}}")?;

    let mut colors = header;
    writeln!(colors, "use super::Palette;\n")?;
    writeln!(colors, "impl Palette {{")?;
    for (column, (name, doc, _)) in palettes.iter().enumerate() {
        writeln!(colors, "    /// {doc}")?;
        writeln!(colors, "    pub const {name}: Self = Self({column});\n")?;
    }
    writeln!(colors, "}}\n")?;
    writeln!(
        colors,
        "/// One RGBA word per preset, in the order of the preset constants."
    )?;
    writeln!(
        colors,
        "pub(super) const COLORS: [[u32; {}]; {}] = [",
        palettes.len(),
        entries.len()
    )?;
    for entry in entries {
        write!(colors, "    [")?;
        for (index, (_, _, values)) in palettes.iter().enumerate() {
            let rgba = values[entry.name.as_str()];
            if index > 0 {
                write!(colors, ", ")?;
            }
            write!(colors, "0x{:08x}", u32::from_be_bytes(rgba.0))?;
        }
        writeln!(colors, "], // {}", entry.name)?;
    }
    writeln!(colors, "];")?;
    Ok(Generated { ids, colors })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "\
// basic
windowBg: #ffffff; // white: fallback for background
windowFgOver: windowBg; // reference to an earlier color
shadowFg: #00000018; // with opacity
historyPeer1UserpicBg2: #d45246 | windowBg; // value with a theme fallback
";

    #[test]
    fn generates_the_palette_struct() {
        let palette = generate(FIXTURE, &[], "fixture").unwrap();
        insta::assert_snapshot!(format!("{}\n{}", palette.ids, palette.colors));
    }

    #[test]
    fn themes_fall_back_to_set_colors_then_defaults() {
        let entries = parse(FIXTURE).unwrap();
        let defaults = resolve(&entries).unwrap();
        let theme = "windowBg: #111111;\nshadowFg: windowBg;\nunknownKey: #222222;\n";
        let colors = theme_colors(&entries, &defaults, theme).unwrap();
        let dark = Rgba([0x11, 0x11, 0x11, 0xff]);
        assert_eq!(colors["windowBg"], dark);
        assert_eq!(colors["shadowFg"], dark);
        // Unset with a set fallback, or a copy of a set color: that color.
        assert_eq!(colors["historyPeer1UserpicBg2"], dark);
        assert_eq!(colors["windowFgOver"], dark);
        // Unset with nothing set to follow: the default.
        let colors = theme_colors(&entries, &defaults, "shadowFg: #000000;\n").unwrap();
        assert_eq!(colors["windowFgOver"], Rgba([0xff, 0xff, 0xff, 0xff]));
    }

    #[test]
    fn rejects_references_to_later_colors() {
        let error = generate("a: b;\nb: #000000;\n", &[], "fixture").unwrap_err();
        assert!(error.to_string().contains("undefined `b`"), "{error}");
    }

    #[test]
    fn rejects_malformed_colors() {
        let error = generate("a: #12345;\n", &[], "fixture").unwrap_err();
        assert!(
            format!("{error:#}").contains("invalid color `#12345`"),
            "{error:#}"
        );
    }

    #[test]
    fn rejects_duplicates() {
        let error = generate("a: #000000;\na: #ffffff;\n", &[], "fixture").unwrap_err();
        assert!(error.to_string().contains("defined twice"), "{error}");
    }
}
