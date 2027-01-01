// Gezeichnete Symbole im 24er-Raster
import QtQuick
Canvas {
    id: g
    property string name
    property color color: "white"
    property real weight: 1.8
    readonly property var paths: ({
        select: "M5 3 L19 11 L12.5 12.8 L9.5 19 Z", pan: "M12 3 V21 M3 12 H21 M9 6 L12 3 L15 6 M9 18 L12 21 L15 18 M6 9 L3 12 L6 15 M18 9 L21 12 L18 15",
        reveal: "M4 15 L13 6 L19 12 L12 19 H8 Z M9 10 L15 16 M12 19 H20", hide: "M7 18 H17 A4 4 0 0 0 17.5 10 A5.5 5.5 0 0 0 7 9 A4.5 4.5 0 0 0 7 18 Z",
        aoe: "M12 4 A8 8 0 1 0 12 20 A8 8 0 1 0 12 4 M12 9 A3 3 0 1 0 12 15 A3 3 0 1 0 12 9", wall: "M3 6 H21 V18 H3 Z M3 12 H21 M9 6 V12 M15 12 V18", room: "M4 4 H20 V20 H4 Z", door: "M6 21 V4 H17 V21 M3 21 H21 M13.5 12.5 V13",
        pin: "M6 3 H18 V21 L12 16 L6 21 Z", laser: "M12 9 A3 3 0 1 0 12 15 A3 3 0 1 0 12 9 M12 2 V5 M12 19 V22 M2 12 H5 M19 12 H22 M5 5 L7 7 M17 17 L19 19 M19 5 L17 7 M5 19 L7 17",
        grid: "M4 4 H20 V20 H4 Z M4 9.3 H20 M4 14.6 H20 M9.3 4 V20 M14.6 4 V20", undo: "M8 5 L4 9 L8 13 M4 9 H14 A5 5 0 0 1 14 19 H9", redo: "M16 5 L20 9 L16 13 M20 9 H10 A5 5 0 0 0 10 19 H15",
        plus: "M12 5 V19 M5 12 H19", x: "M6 6 L18 18 M18 6 L6 18", check: "M5 12.5 L10 17.5 L19 7", down: "M6 9 L12 15 L18 9", right: "M9 6 L15 12 L9 18", up: "M6 15 L12 9 L18 15",
        eye: "M2 12 C5 6.5 8.5 5 12 5 C15.5 5 19 6.5 22 12 C19 17.5 15.5 19 12 19 C8.5 19 5 17.5 2 12 Z M12 9 A3 3 0 1 0 12 15 A3 3 0 1 0 12 9", noeye: "M2 12 C5 6.5 8.5 5 12 5 C15.5 5 19 6.5 22 12 C19 17.5 15.5 19 12 19 C8.5 19 5 17.5 2 12 Z M4 20 L20 4",
        folder: "M3 6 H10 L12 8.5 H21 V19 H3 Z", tomap: "M4 12 H15 M11 7.5 L15.5 12 L11 16.5 M19.5 4 V20", dots: "M5 12 H5.1 M12 12 H12.1 M19 12 H19.1", tv: "M3 5 H21 V17 H3 Z M8 21 H16", moon: "M19 14.5 A8 8 0 1 1 10 4.5 A6.5 6.5 0 0 0 19 14.5 Z",
        light: "M9 17 H15 M10 20 H14 M8.5 14.5 A6 6 0 1 1 15.5 14.5 V17 H8.5 Z", trash: "M5 7 H19 M9 7 V4 H15 V7 M7 7 L8 20 H16 L17 7", find: "M10.5 4 A6.5 6.5 0 1 0 10.5 17 A6.5 6.5 0 1 0 10.5 4 M15.5 15.5 L20 20", menu: "M4 7 H20 M4 12 H20 M4 17 H20",
        fit: "M4 9 V4 H9 M15 4 H20 V9 M20 15 V20 H15 M9 20 H4 V15", swords: "M4 4 L15 15 M20 4 L9 15 M12 18 L18 12 M12 12 L6 18 M6 12 L12 18 M4 20 L8 16 M20 20 L16 16", dice: "M12 3 L20 7.5 V16.5 L12 21 L4 16.5 V7.5 Z M4 7.5 L12 12 L20 7.5 M12 12 V21", layers: "M12 4 L21 9 L12 14 L3 9 Z M3 14 L12 19 L21 14",
        circle: "M12 4 A8 8 0 1 0 12 20 A8 8 0 1 0 12 4", square: "M5 5 H19 V19 H5 Z", cone: "M4 12 L20 5 V19 Z", line: "M4 17 L17 4 L20 7 L7 20 Z", rect: "M3 7 H21 V17 H3 Z", lasso: "M5 9 L13 4 L20 10 L16 18 L8 19 Z", camera: "M4 8 V5 H8 M16 5 H20 V8 M20 16 V19 H16 M8 19 H4 V16 M12 9.5 A2.5 2.5 0 1 0 12 14.5 A2.5 2.5 0 1 0 12 9.5", copy: "M8 8 H20 V20 H8 Z M4 16 V4 H16"
    })
    implicitWidth: 16; implicitHeight: 16
    onNameChanged: requestPaint()
    onColorChanged: requestPaint()
    onWidthChanged: requestPaint()
    onPaint: {
        const c = getContext("2d"); c.reset(); c.scale(width / 24, height / 24)
        c.strokeStyle = g.color; c.lineWidth = name === "dots" ? 3 : g.weight; c.lineCap = "round"; c.lineJoin = "round"
        c.beginPath(); c.path = paths[name] || ""; c.stroke()
    }
}
