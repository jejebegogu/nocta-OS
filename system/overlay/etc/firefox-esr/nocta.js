// Nocta: Voreinstellungen für Firefox (Debian liest alle *.js in /etc/firefox-esr/ als
// Standardwerte; im Profil geänderte Werte bleiben unberührt).
//
// Systemtitelleiste statt Tabs in der Titelleiste: Firefox zeichnet dann keine eigenen
// Fensterknöpfe und bekommt über KDE-server-decoration die Nocta-Titelleiste (kein doppeltes ×).
pref("browser.tabs.inTitlebar", 0);
// Dunkel wie der Desktop: Oberfläche, Webseiten (prefers-color-scheme) und Einstellungsseiten
pref("ui.systemUsesDarkTheme", 1);
pref("layout.css.prefers-color-scheme.content-override", 0);
pref("browser.theme.content-theme", 0);
pref("browser.theme.toolbar-theme", 0);
pref("extensions.activeThemeID", "firefox-compact-dark@mozilla.org");
// Schriften: Inter für die Oberfläche, Webseiten nehmen die Fontconfig-Standards
// (/etc/fonts/local.conf), nicht DejaVu als Ersatz
pref("font.name.sans-serif.x-western", "Inter");
pref("font.name.monospace.x-western", "JetBrains Mono");
// Sprache der Oberfläche wie das System (leer = Systemsprache); Debian liefert Deutsch mit
// firefox-esr-l10n-de, ohne diesen Wert bleibt Firefox aber oft Englisch
pref("intl.locale.requested", "");
