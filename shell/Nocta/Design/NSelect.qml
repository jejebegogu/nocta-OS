// Auswahlfeld: Glasknopf mit Pfeil, Liste klappt als Glasplatte mit Feder auf.
// model: [{value, label}], value: aktueller Wert; activated(value) beim Wählen.
import QtQuick
import QtQuick.Templates as T

T.ComboBox {
    id: c
    property string current: ""
    signal picked(string value)
    textRole: "label"
    valueRole: "value"
    currentIndex: {
        for (let i = 0; i < (model ? model.length : 0); i++) if (model[i].value === current) return i;
        return -1;
    }
    onActivated: (i) => c.picked(model[i].value)
    implicitWidth: 220
    implicitHeight: 30
    focusPolicy: Qt.StrongFocus
    font.family: Theme.fontFamily
    font.pixelSize: Theme.fontSizeBody

    background: Rectangle {
        radius: Theme.radiusMd
        color: c.pressed || c.popup.visible ? Theme.colorStatePressed : (c.hovered ? Qt.rgba(1, 1, 1, 0.10) : Qt.rgba(1, 1, 1, 0.06))
        Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        border.width: c.visualFocus ? 2 : 1
        border.color: c.visualFocus ? Theme.colorFocusRing : Theme.colorEdgeLightSoft
        opacity: c.enabled ? 1 : 0.45
    }
    contentItem: Text {
        leftPadding: 12; rightPadding: 30
        text: c.currentIndex >= 0 ? c.displayText : c.current
        color: Theme.colorTextPrimary; elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
        font: c.font
        opacity: c.enabled ? 1 : 0.45
    }
    indicator: Canvas {
        x: c.width - width - 10; y: (c.height - height) / 2
        width: 12; height: 12
        rotation: c.popup.visible ? 180 : 0
        Behavior on rotation { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
        onPaint: {
            const g = getContext("2d"); g.reset();
            g.strokeStyle = Theme.colorTextSecondary; g.lineWidth = 1.5; g.lineCap = "round"; g.lineJoin = "round";
            g.beginPath(); g.moveTo(2.5, 4.5); g.lineTo(6, 8); g.lineTo(9.5, 4.5); g.stroke();
        }
    }
    delegate: T.ItemDelegate {
        id: d
        required property var modelData
        required property int index
        width: c.popup.width - 12; x: 6
        height: 30
        highlighted: c.highlightedIndex === index
        contentItem: Text {
            leftPadding: 10
            text: d.modelData.label
            color: c.currentIndex === d.index ? Theme.colorAccent : Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
            font.weight: c.currentIndex === d.index ? Font.DemiBold : Font.Normal
            verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight
        }
        background: Rectangle {
            radius: Theme.radiusSm
            color: d.highlighted || d.hovered ? Theme.colorStateHover : "transparent"
            Behavior on color { ColorAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        }
    }
    popup: T.Popup {
        y: c.height + 4
        width: Math.max(c.width, 260)
        implicitHeight: Math.min(list.contentHeight + 12, 320)
        padding: 6
        transformOrigin: Item.Top
        enter: Transition {
            ParallelAnimation {
                NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                NumberAnimation { property: "scale"; from: 0.94; to: 1; duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
            }
        }
        exit: Transition {
            ParallelAnimation {
                NumberAnimation { property: "opacity"; to: 0; duration: Theme.durationClose; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
                NumberAnimation { property: "scale"; to: 0.97; duration: Theme.durationClose; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut }
            }
        }
        contentItem: ListView {
            id: list
            clip: true
            implicitHeight: contentHeight
            model: c.popup.visible ? c.delegateModel : null
            currentIndex: c.highlightedIndex
        }
        background: Rectangle {
            radius: Theme.radiusLg
            color: Theme.colorSurfaceSunken
            border.width: 1; border.color: Theme.colorEdgeLight
            Rectangle { // weicher Schatten
                z: -1; anchors.fill: parent; anchors.topMargin: 4; anchors.margins: -2
                radius: parent.radius + 2; color: Theme.colorBelly
            }
        }
    }
}
