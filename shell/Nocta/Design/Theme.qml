// Automatisch erzeugt aus design/tokens.toml – nicht von Hand ändern.
// Erzeugen: cargo run -p nocta-design --bin nocta-design-gen -- qml > shell/Nocta/Design/Theme.qml
pragma Singleton
import QtQuick

QtObject {
    readonly property color colorAccent: "#ff7c8cff"
    readonly property color colorAccentHover: "#ff929fff"
    readonly property color colorAccentPressed: "#ff6573e6"
    readonly property color colorAccentSubtle: "#297c8cff"
    readonly property color colorBackground: "#ff0b0d12"
    readonly property color colorBorder: "#14ffffff"
    readonly property color colorBorderStrong: "#29ffffff"
    readonly property color colorDanger: "#fff06a6a"
    readonly property color colorDivider: "#0fffffff"
    readonly property color colorEdgeDark: "#a6000000"
    readonly property color colorEdgeLight: "#26ffffff"
    readonly property color colorEdgeLightSoft: "#0dffffff"
    readonly property color colorFocusRing: "#b37c8cff"
    readonly property color colorInfo: "#ff5ab4f0"
    readonly property color colorOverlay: "#80000000"
    readonly property color colorSheen: "#14ffffff"
    readonly property color colorStateHover: "#0dffffff"
    readonly property color colorStatePressed: "#1affffff"
    readonly property color colorStateSelected: "#337c8cff"
    readonly property color colorSuccess: "#ff4cc38a"
    readonly property color colorSurface: "#d915181f"
    readonly property color colorSurfaceRaised: "#e61d212b"
    readonly property color colorSurfaceSunken: "#ff0f1117"
    readonly property color colorTextDisabled: "#ff4a505c"
    readonly property color colorTextOnAccent: "#ffffffff"
    readonly property color colorTextPrimary: "#fff2f4f8"
    readonly property color colorTextSecondary: "#ffa9b0be"
    readonly property color colorTextTertiary: "#ff6e7685"
    readonly property color colorWarning: "#fff2b84b"
    readonly property int radiusFull: 9999
    readonly property int radiusLg: 14
    readonly property int radiusMd: 10
    readonly property int radiusSm: 6
    readonly property int radiusXl: 20
    readonly property int radiusXs: 4
    readonly property int spacingLg: 16
    readonly property int spacingMd: 12
    readonly property int spacingSm: 8
    readonly property int spacingXl: 24
    readonly property int spacingXs: 4
    readonly property int spacingXxl: 32
    readonly property int spacingXxs: 2
    readonly property int spacingXxxl: 48
    readonly property string fontFamily: "Inter"
    readonly property string fontFamilyMono: "JetBrains Mono"
    readonly property int fontSizeCaption: 11
    readonly property int fontSizeBody: 13
    readonly property int fontSizeBodyLg: 15
    readonly property int fontSizeTitle: 17
    readonly property int fontSizeHeadline: 22
    readonly property int fontSizeDisplay: 32
    readonly property real lineHeight: 1.4
    readonly property int durationInstant: 80
    readonly property int durationFast: 150
    readonly property int durationNormal: 220
    readonly property int durationSlow: 320
    readonly property var easeStandard: [0.2, 0, 0, 1, 1, 1]
    readonly property var easeDecelerate: [0, 0, 0, 1, 1, 1]
    readonly property var easeAccelerate: [0.3, 0, 1, 1, 1, 1]
    readonly property int panelHeight: 30
    readonly property int dockIconSize: 48
    readonly property int titlebarHeight: 38
}
