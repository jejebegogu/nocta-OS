import QtQuick
import "Model.js" as M
Flow {
    id: f
    property string path
    property string current
    spacing: 5
    Repeater { model: [["", "Nothing"], ["a", "Action"], ["b", "Bonus action"], ["r", "Reaction"]]; Tag { required property var modelData; text: modelData[1]; dot: modelData[0]; on: f.current === modelData[0]; onHit: M.put(f.path, modelData[0]) } }
}
