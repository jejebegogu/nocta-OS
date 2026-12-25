// Automatisch erzeugt aus design/tokens.toml – nicht von Hand ändern.
// Erzeugen: cargo run -p nocta-design --bin nocta-design-gen -- qml > shell/Nocta/Design/Theme.qml
pragma Singleton
import QtQuick

QtObject {
    readonly property color colorAccent: "#ff5ee8d2"
    readonly property color colorAccentHover: "#ff8af0e0"
    readonly property color colorAccentPressed: "#ff3ccfb8"
    readonly property color colorAccentSubtle: "#295ee8d2"
    readonly property color colorBackground: "#ff1e2b35"
    readonly property color colorBelly: "#40000000"
    readonly property color colorBorder: "#29ffffff"
    readonly property color colorBorderStrong: "#3dffffff"
    readonly property color colorDanger: "#ffff9a80"
    readonly property color colorDivider: "#1affffff"
    readonly property color colorEdgeDark: "#4d000000"
    readonly property color colorEdgeLight: "#47ffffff"
    readonly property color colorEdgeLightSoft: "#1fffffff"
    readonly property color colorFieldEnd: "#ffa78bfa"
    readonly property color colorFocusRing: "#ff9cf5e6"
    readonly property color colorGlowCoral: "#ffc4644d"
    readonly property color colorGlowLagoon: "#ff2a9d8f"
    readonly property color colorGlowSun: "#ffb8963a"
    readonly property color colorInfo: "#ff8ccbf2"
    readonly property color colorOverlay: "#8c000000"
    readonly property color colorSheen: "#33ffffff"
    readonly property color colorStateHover: "#14ffffff"
    readonly property color colorStatePressed: "#2e000000"
    readonly property color colorStateSelected: "#335ee8d2"
    readonly property color colorSuccess: "#ff5ee8d2"
    readonly property color colorSurface: "#73243440"
    readonly property color colorSurfaceRaised: "#9e3a4e5c"
    readonly property color colorSurfaceSunken: "#ff17222a"
    readonly property color colorTextDisabled: "#ff5f7378"
    readonly property color colorTextOnAccent: "#ff062b26"
    readonly property color colorTextOnDanger: "#ff3a0d03"
    readonly property color colorTextPrimary: "#fff4fbfa"
    readonly property color colorTextSecondary: "#ffbccdd0"
    readonly property color colorTextTertiary: "#ff8fa4a9"
    readonly property color colorWarning: "#ffffd866"
    readonly property int radiusFull: 9999
    readonly property int radiusLg: 14
    readonly property int radiusMd: 10
    readonly property int radiusSm: 8
    readonly property int radiusXl: 22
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
    readonly property real motionFactor: typeof NoctaMotion !== "undefined" && NoctaMotion !== null ? NoctaMotion.factor : 1
    readonly property int durationInstant: Math.round(80 * motionFactor)
    readonly property int durationFast: Math.round(150 * motionFactor)
    readonly property int durationNormal: Math.round(220 * motionFactor)
    readonly property int durationSlow: Math.round(320 * motionFactor)
    readonly property int durationHover: Math.round(160 * motionFactor)
    readonly property int durationPress: Math.round(90 * motionFactor)
    readonly property int durationOpen: Math.round(280 * motionFactor)
    readonly property int durationClose: Math.round(190 * motionFactor)
    readonly property var easeStandard: [0.2, 0, 0, 1, 1, 1]
    readonly property var easeDecelerate: [0, 0, 0, 1, 1, 1]
    readonly property var easeAccelerate: [0.3, 0, 1, 1, 1, 1]
    readonly property var easeOut: [0.16, 1, 0.3, 1, 1, 1]
    readonly property var easeSpring: [0.34, 1.32, 0.64, 1, 1, 1]
    readonly property int panelHeight: 30
    readonly property int dockIconSize: 48
    readonly property int titlebarHeight: 32
}
