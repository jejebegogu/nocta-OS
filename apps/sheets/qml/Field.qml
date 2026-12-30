// Eingabezeile für einen Wert des Bogens. Zu langer Text läuft hin und her, solange nicht getippt wird
import QtQuick
import Nocta.Design
import "Model.js" as M
Item {
    id: f
    property string path
    property string label
    property string placeholder
    property bool number
    property bool center: number
    property bool bold
    property real size: 13
    property bool bare            // ohne Grund (Überschriften)
    property var hints: null      // Funktion(Text) → [{n, s?, …}]; pick(Zeile) übernimmt sie
    property bool hintsOnFocus: true
    property string tip
    property bool noNode
    property bool grid            // Slot-Tabelle: Zeichen daneben
    property bool dragName        // Name eines Eintrags: Ziehen nach oben oder unten zieht den Eintrag
    property alias input: t
    readonly property bool active: t.activeFocus
    readonly property string value: String(Doc.v(path))
    // Zahlenfelder nehmen Formeln an: ohne Fokus steht das Ergebnis da, beim Bearbeiten die Formel
    readonly property bool calc: M.isCalc(path)
    readonly property var sum: { Doc.rev; return calc && Doc.open && M.at(path) !== undefined ? M.calc(path) : null }
    readonly property bool covered: !!sum && sum.f && !t.activeFocus
    readonly property bool wrong: !!sum && sum.err !== "" && !t.activeFocus
    function calcHint() { const a = M.calcHints(path, t.text, t.cursorPosition); if (a.length) Doc.top.hint(box, a, r => { t.text = r.full; t.cursorPosition = r.pos; M.type(path, t.text) }); else Doc.top.closePop() }
    signal edited(string text)
    signal pick(var row)
    signal gone()
    signal enter()
    implicitWidth: 100; implicitHeight: box.y + box.height
    onValueChanged: if (t.text !== value) t.text = value
    Component.onCompleted: t.text = value
    function focusIt() { t.forceActiveFocus(); t.cursorPosition = t.length }
    function hint() { if (!hints) return; const a = hints(t.text); if (a.length) Doc.top.hint(box, a, r => f.pick(r)); else Doc.top.closePop() }
    onPick: r => { if (f.pathPick) { M.snap(); M.setp(f.path, r.n); M.view.changed(true); M.view.dirty(); Doc.top.closePop() } }
    property bool pathPick: true
    Txt { id: lab; visible: f.label !== ""; text: f.label; font.pixelSize: 11; font.weight: Font.Medium; color: "#b4c6ca"; x: 2; height: visible ? 17 : 0; elide: Text.ElideRight; width: parent.width - 2 }
    Rectangle {
        id: box
        y: lab.height; width: f.width; height: Math.round(f.size * 1.42) + (f.size > 15 ? 18 : 12); radius: 8
        color: t.activeFocus ? "#b8101920" : f.bare ? (hh.hovered ? "#0fffffff" : "transparent") : hh.hovered ? "#1fffffff" : "#13ffffff"
        border { width: 1; color: t.activeFocus ? Theme.colorFocusRing : f.wrong ? Theme.colorDanger : "transparent" }
        Behavior on color { ColorAnimation { duration: Theme.durationHover } }
        HoverHandler { id: hh }
        Item {
            id: clip; anchors { fill: parent; leftMargin: 8; rightMargin: 8 } clip: true
            readonly property real over: t.activeFocus ? 0 : Math.max(0, t.contentWidth - width)
            TextInput {
                id: t
                opacity: f.covered ? 0 : 1
                x: -run.at; width: clip.over > 0 ? contentWidth + 2 : clip.width; height: clip.height
                verticalAlignment: TextInput.AlignVCenter
                horizontalAlignment: f.center && clip.over <= 0 ? TextInput.AlignHCenter : TextInput.AlignLeft
                color: f.wrong ? Theme.colorDanger : Theme.colorTextPrimary; selectionColor: Qt.alpha(Theme.colorAccent, 0.45); selectedTextColor: color
                font { family: Theme.fontFamily; pixelSize: f.size; weight: f.bold ? Font.DemiBold : Font.Normal }
                selectByMouse: true; activeFocusOnTab: true; clip: false
                inputMethodHints: f.number ? Qt.ImhFormattedNumbersOnly : Qt.ImhNone
                Accessible.name: f.label || f.placeholder
                onTextEdited: { f.edited(text); if (f.path) M.type(f.path, text); if (f.hints) f.hint(); else if (f.calc) f.calcHint() }
                onActiveFocusChanged: { if (activeFocus) { if (Doc.page) Doc.page.keep(f); if (f.hints && f.hintsOnFocus) f.hint() } else { deselect(); if (f.calc) Doc.top.closePop(); f.gone() } }
                Keys.onEscapePressed: { Doc.top.closePop(); focus = false }
                Keys.onReturnPressed: go()
                Keys.onEnterPressed: go()
                function go() { if (!f.calc) f.enter(); else if (!Doc.top.hintPicked()) { Doc.top.closePop(); focus = false } }
                Keys.onPressed: e => { if (e.key === Qt.Key_Down && (f.hints || f.calc) && Doc.top.hintMove(1) || e.key === Qt.Key_Up && (f.hints || f.calc) && Doc.top.hintMove(-1)) e.accepted = true }
            }
            QtObject {
                id: run
                property real at: 0
            }
            SequentialAnimation {
                running: clip.over > 1 && Theme.motionFactor > 0 && f.visible; loops: Animation.Infinite
                onRunningChanged: if (!running) run.at = 0
                PauseAnimation { duration: 1400 }
                NumberAnimation { target: run; property: "at"; to: clip.over; duration: clip.over / 32 * 1000 }
                PauseAnimation { duration: 1400 }
                NumberAnimation { target: run; property: "at"; to: 0; duration: clip.over / 32 * 1000 }
            }
        }
        Txt { visible: f.covered; text: { Doc.rev; return f.covered ? M.shown(f.path) : "" } color: Theme.colorAccent; font: t.font; anchors { fill: parent; leftMargin: 8; rightMargin: 8 } horizontalAlignment: f.center ? Text.AlignHCenter : Text.AlignLeft; elide: Text.ElideRight }
        Txt { objectName: "ph"; visible: t.text === "" && t.preeditText === ""; text: f.placeholder; color: "#c08fa4a9"; font.pixelSize: f.size; font.weight: f.bold ? Font.DemiBold : Font.Normal; anchors { fill: parent; leftMargin: 8; rightMargin: 8 } horizontalAlignment: f.center ? Text.AlignHCenter : Text.AlignLeft; elide: Text.ElideRight }
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.RightButton; cursorShape: Qt.IBeamCursor; onClicked: { if (!t.activeFocus) { t.forceActiveFocus() } Doc.top.editMenu(t) } }
        // Vor dem Fokus: Klick setzt den Cursor, Ziehen nach oben oder unten nimmt den ganzen Eintrag mit
        Loader { anchors.fill: parent; active: f.dragName && !t.activeFocus; sourceComponent: MouseArea {
            property point from
            cursorShape: Qt.IBeamCursor; preventStealing: true
            onPressed: e => from = Qt.point(e.x, e.y)
            onPositionChanged: e => { if (Doc.top.dragging) Doc.top.dragMove(this, e); else if (Math.abs(e.y - from.y) > 16) Doc.top.dragStart(f.path, this, e) }
            onReleased: e => { if (Doc.top.dragging) Doc.top.dragEnd(true); else { t.forceActiveFocus(); const p = mapToItem(t, e.x, e.y); t.cursorPosition = t.positionAt(p.x, p.y) } }
            onCanceled: Doc.top.dragEnd(false)
        } }
        Node { visible: !f.noNode; node: { Doc.srev; return f.noNode || !f.path || !Doc.open ? "" : M.nodeOf(f.path) } field: true; near: hh.hovered || t.activeFocus; outside: f.grid; linkable: !/\.#/.test(f.path) || /^ac\./.test(f.path) && /\.v$/.test(f.path) }
        Why { on: (f.calc || f.number) && f.path !== "" && !f.grid && hh.hovered && !t.activeFocus; what: () => M.whyField(f.path) }
        Tip { on: hh.hovered && !t.activeFocus && !f.calc && !(f.number && f.value !== ""); text: f.tip }
    }
}
