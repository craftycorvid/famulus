// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus.app's Info.plist.

/// The app's bundle identifier (design plan, P8).
pub const IDENTIFIER: &str = "io.github.craftycorvid.Famulus";

pub struct BundleInfo {
    pub identifier: String,
    pub name: String,
    pub executable: String,
    /// `CFBundleShortVersionString`: up to three integers.
    pub short_version: String,
    /// `CFBundleVersion`.
    pub build: u64,
    pub minimum_system: String,
    pub category: String,
    pub copyright: String,
}

impl BundleInfo {
    pub fn famulus(short_version: &str, build: u64) -> Self {
        BundleInfo {
            identifier: IDENTIFIER.into(),
            name: "Famulus".into(),
            executable: "famulus".into(),
            short_version: short_version.into(),
            build,
            minimum_system: "11.0".into(),
            category: "public.app-category.utilities".into(),
            copyright: "Famulus contributors. GPL-3.0-or-later.".into(),
        }
    }
}

/// A Cargo version as macOS wants it: the release part only, one to three integers.
pub fn short_version(cargo_version: &str) -> Result<String, String> {
    let bad = || format!("{cargo_version:?} isn't a version macOS accepts (one to three integers)");
    let end = cargo_version
        .find(['-', '+'])
        .unwrap_or(cargo_version.len());
    let (core, rest) = cargo_version.split_at(end);
    let parts: Vec<&str> = core.split('.').collect();
    let integers = parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !integers || parts.len() > 3 || rest.len() == 1 {
        return Err(bad());
    }
    Ok(core.to_owned())
}

/// `CFBundleVersion`: a non-negative integer.
pub fn build_number(text: &str) -> Result<u64, String> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "the build number {text:?} isn't a non-negative integer"
        ));
    }
    text.parse()
        .map_err(|e| format!("the build number {text:?}: {e}"))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn info_plist(info: &BundleInfo) -> String {
    let strings = [
        ("CFBundleDevelopmentRegion", "en".to_owned()),
        ("CFBundleDisplayName", info.name.clone()),
        ("CFBundleExecutable", info.executable.clone()),
        ("CFBundleIdentifier", info.identifier.clone()),
        ("CFBundleInfoDictionaryVersion", "6.0".to_owned()),
        ("CFBundleName", info.name.clone()),
        ("CFBundlePackageType", "APPL".to_owned()),
        ("CFBundleShortVersionString", info.short_version.clone()),
        ("CFBundleVersion", info.build.to_string()),
        ("LSApplicationCategoryType", info.category.clone()),
        ("LSMinimumSystemVersion", info.minimum_system.clone()),
    ];
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    for (key, value) in strings {
        out += &format!(
            "\t<key>{key}</key>\n\t<string>{}</string>\n",
            escape(&value)
        );
    }
    out += "\t<key>NSHighResolutionCapable</key>\n\t<true/>\n";
    out += &format!(
        "\t<key>NSHumanReadableCopyright</key>\n\t<string>{}</string>\n",
        escape(&info.copyright)
    );
    out += "</dict>\n</plist>\n";
    out
}

#[cfg(test)]
#[path = "plist_tests.rs"]
mod tests;
