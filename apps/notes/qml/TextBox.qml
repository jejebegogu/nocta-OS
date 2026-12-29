// Eingabefeld genau über dem Text auf dem Blatt: gleiche Schrift, gleicher Zeilenabstand wie beim
// Zeichnen (textbox.h), nur vergrößert.
import QtQuick
import Nocta.Design

Item {
    id: t
    property var canvas
    readonly property var st: canvas.editStyle
    readonly property real k: canvas.pxPerMm / (st.unit || 10)
    readonly property rect box: canvas.editBox
    visible: canvas.editing
    // Umfasst auch den Rand des Zettels, damit man nicht versehentlich daneben tippt
    x: box.x; y: box.y; width: box.width; height: box.height; rotation: st.angle || 0
    property bool loading: false
    function begin() { loading = true; edit.text = st.text || ""; canvas.formatDocument(edit.textDocument); loading = false; edit.cursorPosition = edit.length; focusText() }
    function focusText() { edit.forceActiveFocus() }
    onVisibleChanged: if (!visible && canvas.current) canvas.forceActiveFocus()

    Rectangle { anchors.fill: parent; anchors.margins: -(t.st.pad || 0) * t.canvas.pxPerMm - 5; radius: 6; color: "transparent"; border.width: 1.5; border.color: Theme.colorGlowLagoon; antialiasing: true }
    TextEdit {
        id: edit
        width: t.width / t.k; height: Math.max(contentHeight, t.height / t.k)
        scale: t.k; transformOrigin: Item.TopLeft
        color: t.st.color || "#000000"; wrapMode: TextEdit.Wrap; textFormat: TextEdit.PlainText; selectByMouse: true; persistentSelection: true
        selectionColor: Theme.colorAccent; selectedTextColor: "#062B26"
        font { family: t.st.family || Theme.fontFamily; pixelSize: t.st.pixel || 40; bold: !!t.st.bold; italic: !!t.st.italic; hintingPreference: Font.PreferNoHinting }
        cursorDelegate: Rectangle { visible: edit.activeFocus; width: 2 / t.k; color: Theme.colorAccent
            SequentialAnimation on opacity { running: edit.activeFocus; loops: Animation.Infinite; PauseAnimation { duration: 500 } NumberAnimation { to: 0; duration: 120 } PauseAnimation { duration: 380 } NumberAnimation { to: 1; duration: 120 } } }
        onTextChanged: if (!t.loading && t.canvas.editing) t.canvas.setEditText(text)
        onCursorRectangleChanged: if (activeFocus && t.visible) Qt.callLater(() => { if (t.canvas.editing) t.canvas.reveal(mapToItem(t.canvas, cursorRectangle)) })
    }
    // Schrift oder Papier geändert: Zeilenabstand nachziehen
    readonly property string shape: [st.family, st.pixel, st.bold, st.italic, st.aligned, st.fill, st.frame].join()
    onShapeChanged: if (canvas.editing) Qt.callLater(() => { if (t.canvas.editing) t.canvas.formatDocument(edit.textDocument) })

    Item {
        width: tools.implicitWidth + 16; height: 48
        Glass { canvas: t.canvas; radius: 24; at: Qt.point(t.x, t.y + parent.y) }
        y: t.box.y > 76 + t.canvas.insets.y ? -(t.st.pad || 0) * t.canvas.pxPerMm - 60 : t.height + (t.st.pad || 0) * t.canvas.pxPerMm + 12
        Row {
        id: tools; anchors.centerIn: parent; spacing: 6
        TextButton { icon: "hand"; label: qsTr("Verschieben"); onClicked: t.canvas.finishEdit(true) }
        TextButton { icon: "check"; label: qsTr("Fertig"); main: true; onClicked: t.canvas.finishEdit() }
        }
    }
}
