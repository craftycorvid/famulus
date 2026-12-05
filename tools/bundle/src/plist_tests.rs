// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn the_short_version_drops_pre_release_and_build_metadata() {
    assert_eq!(short_version("0.1.0-dev").unwrap(), "0.1.0");
    assert_eq!(short_version("1.2.3").unwrap(), "1.2.3");
    assert_eq!(short_version("2.0.0+abc").unwrap(), "2.0.0");
    assert_eq!(short_version("3.1-rc.1").unwrap(), "3.1");
}

#[test]
fn versions_macos_cannot_take_are_rejected() {
    for bad in ["", "dev", "1..2", "1.2.3.4", "1.x.3", "-1.0", "1.2.3-"] {
        assert!(short_version(bad).is_err(), "{bad:?} was accepted");
    }
}

#[test]
fn the_build_number_is_a_non_negative_integer() {
    assert_eq!(build_number("0").unwrap(), 0);
    assert_eq!(build_number("1234").unwrap(), 1234);
    for bad in ["", "-1", "1.5", "abc", " 7"] {
        assert!(build_number(bad).is_err(), "{bad:?} was accepted");
    }
}

#[test]
fn the_info_plist_has_every_key() {
    let plist = info_plist(&BundleInfo::famulus("0.1.0", 42));
    assert_eq!(
        plist,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>Famulus</string>
	<key>CFBundleExecutable</key>
	<string>famulus</string>
	<key>CFBundleIdentifier</key>
	<string>io.github.craftycorvid.Famulus</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>Famulus</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>0.1.0</string>
	<key>CFBundleVersion</key>
	<string>42</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.utilities</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSHumanReadableCopyright</key>
	<string>Famulus contributors. GPL-3.0-or-later.</string>
</dict>
</plist>
"#
    );
}

#[test]
fn text_is_escaped() {
    let mut info = BundleInfo::famulus("1.0.0", 1);
    info.copyright = "A & B <c> \"d\" 'e'".into();
    let plist = info_plist(&info);
    assert!(
        plist.contains("<string>A &amp; B &lt;c&gt; &quot;d&quot; &apos;e&apos;</string>"),
        "{plist}"
    );
}
