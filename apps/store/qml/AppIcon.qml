// App-Symbol: echtes Icon aus dem Theme bzw. Desktop-Eintrag (image://appicon), sonst eine
// Kachel mit Anfangsbuchstaben in einer Farbe aus dem Namen.
import QtQuick
import Nocta.Design

Item {
    id: a
    property string icon: ""
    property string name: ""
    readonly property var palette: ["#5EE8D2", "#C4644D", "#B8963A", "#8CCBF2", "#E07A93", "#2A9D8F"]
    function hash(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return h }
    readonly property bool real: img.status === Image.Ready && img.implicitWidth > 1
    width: 44; height: 44
    Image {
        id: img
        anchors.fill: parent
        // absoluter Pfad (z. B. zwischengespeichertes Herstellersymbol) direkt, sonst Theme
        source: a.icon === "" ? "" : a.icon.startsWith("/") ? "file://" + a.icon : "image://appicon/" + a.icon
        sourceSize: Qt.size(a.width * 2, a.height * 2)
        smooth: true; mipmap: true
        visible: a.real
    }
    Rectangle {
        id: tile
        visible: !a.real
        anchors.fill: parent; radius: Math.round(a.width / 4)
        readonly property color c: a.palette[a.hash(a.name) % a.palette.length]
        gradient: Gradient {
            GradientStop { position: 0; color: Qt.lighter(tile.c, 1.15) }
            GradientStop { position: 1; color: Qt.darker(tile.c, 1.6) }
        }
        border.width: 1; border.color: Theme.colorEdgeLight
        Text { anchors.centerIn: parent; text: a.name.charAt(0).toUpperCase(); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Math.round(a.width * 0.45); font.weight: Font.Bold }
    }
}
