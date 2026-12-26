// Glasplatte hinter einem Bedienfeld über dem Blatt; füllt ihr Elternteil samt Schatten
import QtQuick
import Nocta.Notes

GlassItem {
    anchors.fill: parent; anchors.margins: -pad
    at: parent ? Qt.point(parent.x, parent.y) : Qt.point(0, 0)
}
