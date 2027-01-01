// Das Gewählte: HP, Status, Bewegung, Größe; oder Fläche, Wände, Tür, Notiz
import QtQuick
import Nocta.Design
Flickable {
    id: i
    readonly property var f: board.focus
    readonly property var t: f.first || ({})
    readonly property var ids: f.tokens || []
    readonly property real half: (width - 8) / 2
    clip: true; contentHeight: col.height + 20; boundsBehavior: Flickable.StopAtBounds
    function num(s) { return parseFloat(String(s).replace(",", ".")) }
    function type(d) { contentY = 0; dmg.input.forceActiveFocus(); dmg.text = d; dmg.input.cursorPosition = d.length }
    function roll(s) { const v = board.calc(s); if (v === undefined && s.trim() !== "") win.toast(qsTr("Das ist keine Zahl und kein Würfel. So geht es: 12, 8+5 oder 2d6+3")); return v }
    function hit(k) { const v = roll(dmg.text); if (v === undefined) return; k === "temp" ? board.addTemp(ids, Math.abs(v)) : board.damage(ids, k === "heal" ? -Math.abs(v) : k === "half" ? Math.floor(Math.abs(v) / 2) : Math.abs(v)); dmg.text = ""; win.calm() }
    function set(k, v) { board.setToken(ids, k, v) }

    Column { id: col; width: parent.width; spacing: 10
        Txt { visible: !i.f.kind; width: parent.width; wrapMode: Text.Wrap; color: Theme.colorTextTertiary; text: qsTr("Wähle ein Token, dann stehen hier HP, Status und Bewegung. Tippe einfach eine Zahl und Enter: Das ist Schaden.") }

        // ---- Tokens ----
        Column { visible: i.f.kind === "tokens"; width: parent.width; spacing: 10
            Row { width: parent.width; spacing: 8
                Image { width: 44; height: 44; source: i.t.img ? "image://token/" + i.t.img + "?" + (i.t.round ? "r" : "") : ""; sourceSize: Qt.size(128, 128); fillMode: Image.PreserveAspectFit; mipmap: true }
                Field { visible: i.f.n === 1; width: parent.width - 52; anchors.verticalCenter: parent.verticalCenter; value: i.t.name || ""; onDone: v => i.set("name", v) }
                Txt { visible: i.f.n > 1; anchors.verticalCenter: parent.verticalCenter; text: qsTr("%1 Tokens").arg(i.f.n || 0); font { pixelSize: 15; weight: Font.DemiBold } } }
            Row { spacing: 6
                Field { id: dmg; width: i.width - 6 - 76; placeholder: qsTr("12 oder 2d6+3"); onEnter: i.hit("damage") }
                Btn { width: 76; kind: "danger"; text: qsTr("Schaden"); onHit: i.hit("damage") } }
            Row { spacing: 6
                Btn { small: true; width: (i.width - 12) / 3; text: qsTr("Halb"); tip: qsTr("Halber Schaden, abgerundet"); onHit: i.hit("half") }
                Btn { small: true; width: (i.width - 12) / 3; text: qsTr("Heilen"); onHit: i.hit("heal") }
                Btn { small: true; width: (i.width - 12) / 3; text: qsTr("Temp HP"); tip: qsTr("Temp HP stapeln sich nicht, der höhere Wert gilt"); onHit: i.hit("temp") } }
            Row { spacing: 8
                Field { width: (i.width - 16) / 3; label: qsTr("HP"); center: true; value: String(i.t.hp || 0); onDone: v => i.set("hp", i.num(v) || 0) }
                Field { width: (i.width - 16) / 3; label: qsTr("Maximum"); center: true; value: String(i.t.max || 0); tip: qsTr("0: dieses Token hat keine HP"); onDone: v => i.set("max", i.num(v) || 0) }
                Field { width: (i.width - 16) / 3; label: qsTr("Temp"); center: true; value: String(i.t.temp || 0); onDone: v => i.set("temp", i.num(v) || 0) } }
            Flow { width: parent.width; spacing: 6
                Repeater { model: i.t.st || []
                    Rectangle { required property var modelData; width: sn.implicitWidth + 40; height: 26; radius: 13; color: Qt.alpha(modelData.c, 0.22); border { width: 1; color: modelData.c }
                        Txt { id: sn; x: 11; height: parent.height; text: parent.modelData.n + (parent.modelData.r ? " · " + parent.modelData.r : ""); font.pixelSize: 12 }
                        IconBtn { anchors { right: parent.right; rightMargin: 3; verticalCenter: parent.verticalCenter } size: 20; name: "x"; tip: qsTr("Entfernen"); onHit: board.setStatus(i.ids, parent.modelData.n, parent.modelData.c, 0, false) } } }
                Btn { small: true; glyph: "plus"; text: qsTr("Status"); onHit: win.openStatus(i.ids) } }
            Row { spacing: 8
                Field { width: (i.width - 16) / 3; label: qsTr("Bewegung ft"); center: true; value: String(i.t.speed === undefined ? 30 : i.t.speed); tip: qsTr("0: lässt sich frei schieben, ohne Zählen"); onDone: v => i.set("speed", i.num(v) || 0) }
                Field { width: (i.width - 16) / 3; label: qsTr("Licht ft"); center: true; value: String(i.t.light || 0); tip: qsTr("So weit sieht es. Deckt Ebenen mit Adaptive FOW auf"); onDone: v => i.set("light", i.num(v) || 0) }
                Field { width: (i.width - 16) / 3 - 30; label: qsTr("Initiative"); center: true; value: i.f.init === undefined ? "" : String(i.f.init); placeholder: "–"; tip: qsTr("Zahl oder Würfel, z. B. d20+3"); onDone: v => { if (v.trim() === "") { for (const x of i.ids) board.dropInit(x) } else { const n = i.roll(v); if (n !== undefined) board.setInit(i.ids, n) } } }
                IconBtn { anchors.bottom: parent.bottom; size: 22; name: "dice"; tip: qsTr("d20 würfeln"); onHit: board.rollInit(i.ids) } }
            Column { spacing: 4; Txt { text: qsTr("Größe"); font.pixelSize: 11; color: Theme.colorTextTertiary }
                Segments { cell: (i.width - 6) / 6; value: i.t.size; onPick: k => i.set("size", k); rows: [{ k: 0.5, n: "T", tip: "Tiny · ½" }, { k: 1, n: "M", tip: "Small, Medium · 1" }, { k: 2, n: "L", tip: "Large · 2×2" }, { k: 3, n: "H", tip: "Huge · 3×3" }, { k: 4, n: "G", tip: "Gargantuan · 4×4" }, { k: 5, n: "5", tip: "5×5" }] } }
            Toggle { text: qsTr("Rund zuschneiden"); on: !!i.t.round; onFlip: v => i.set("round", v) }
            Column { visible: (i.f.pieces || []).length > 0; width: parent.width; spacing: 8
                Rectangle { width: parent.width; height: 1; color: Theme.colorDivider }
                Toggle { text: qsTr("Vor der Party versteckt"); on: !!i.f.hidden; onFlip: v => board.setHidden(i.f.pieces, v) }
                Row { spacing: 6
                    Btn { small: true; glyph: "layers"; text: win.layerName(i.f.layer); tip: qsTr("Ebene wechseln"); onHit: win.menu(mapToItem(null, 0, 30), win.itemLayers().map(l => ({ n: l.name, g: l.id === i.f.layer ? "check" : "", f: () => board.toLayer(i.f.pieces, l.id) }))) }
                    Btn { small: true; glyph: "x"; text: qsTr("Weg"); tip: qsTr("Von der Map nehmen (Entf). Im Inventar bleibt es"); onHit: board.removeSel() } } }
            Btn { visible: !(i.f.pieces || []).length; small: true; glyph: "tomap"; text: qsTr("Auf die Map"); onHit: board.dropOnMap(i.ids, win.stage.middle.x, win.stage.middle.y) } }

        // ---- Fläche ----
        Column { visible: i.f.kind === "aoe"; width: parent.width; spacing: 10
            Txt { text: qsTr("Zauberfläche"); font { pixelSize: 15; weight: Font.DemiBold } }
            Field { width: parent.width; label: qsTr("Name auf der Map"); value: i.f.name || ""; onDone: v => board.setAoe("name", v) }
            Row { spacing: 8
                Field { width: i.half; label: i.f.shape === "circle" ? qsTr("Radius ft") : qsTr("Länge ft"); center: true; value: String(i.f.size || 0); onDone: v => { const n = i.num(v); if (n > 0) board.setAoe("size", n) } }
                Field { visible: i.f.shape === "line"; width: i.half; label: qsTr("Breite ft"); center: true; value: String(i.f.width || 0); onDone: v => { const n = i.num(v); if (n > 0) board.setAoe("width", n) } } }
            Column { visible: i.f.shape === "cone" || i.f.shape === "line"; spacing: 2; Txt { text: qsTr("Drehung"); font.pixelSize: 11; color: Theme.colorTextTertiary } Slide { width: i.width; from: -180; to: 180; step: 5; value: i.f.rot || 0; onSlid: v => board.setAoe("rot", v) } }
            Swatches { width: parent.width; value: i.f.color || "white"; onPick: c => board.setAoe("color", c) }
            Toggle { text: qsTr("Vor der Party versteckt"); on: !!i.f.hidden; onFlip: v => board.setHidden(board.sel, v) }
            Btn { small: true; kind: "danger"; glyph: "trash"; text: qsTr("Löschen"); onHit: board.removeSel() } }

        // ---- Wände ----
        Column { visible: i.f.kind === "wall"; width: parent.width; spacing: 10
            Txt { text: qsTr("%1 Wände gewählt").arg(i.f.n || 0); font { pixelSize: 15; weight: Font.DemiBold } }
            Txt { width: parent.width; wrapMode: Text.Wrap; color: Theme.colorTextSecondary; text: i.f.closed ? qsTr("Das ist ein geschlossener Raum. Als eigene Ebene wird er für die Party schwarz, bis ein Token hineinsieht.") : qsTr("Wähle mindestens 3 Wände, die zusammen einen geschlossenen Raum ergeben (Strg oder Umschalt und Klick, oder einen Rahmen ziehen).") }
            Field { id: room; visible: !!i.f.closed; width: parent.width; placeholder: qsTr("Name, z. B. RAUM 1 LINKS"); onEnter: t => { board.addRoomFog(t); room.text = "" } }
            Btn { visible: !!i.f.closed; kind: "primary"; glyph: "light"; text: qsTr("Adaptive FOW"); onHit: { board.addRoomFog(room.text); room.text = "" } }
            Btn { small: true; kind: "danger"; glyph: "trash"; text: qsTr("Löschen"); onHit: board.removeSel() } }

        // ---- Tür ----
        Column { visible: i.f.kind === "door"; width: parent.width; spacing: 10
            Txt { text: i.f.open ? qsTr("Tür, offen") : qsTr("Tür, geschlossen"); font { pixelSize: 15; weight: Font.DemiBold } }
            Txt { width: parent.width; wrapMode: Text.Wrap; color: Theme.colorTextSecondary; text: qsTr("An den Enden länger oder kürzer ziehen. Rechtsklick öffnet und schließt.") }
            Btn { kind: "primary"; glyph: "door"; text: i.f.open ? qsTr("Schließen") : qsTr("Öffnen"); onHit: board.toggleDoor(i.f.id) }
            Btn { small: true; kind: "danger"; glyph: "trash"; text: qsTr("Löschen"); onHit: board.removeSel() } }

        // ---- Notiz ----
        Column { visible: i.f.kind === "pin"; width: parent.width; spacing: 10
            Txt { text: qsTr("Geheime Notiz"); font { pixelSize: 15; weight: Font.DemiBold } }
            Field { width: parent.width; placeholder: qsTr("Titel, z. B. Fallgrube"); value: i.f.title || ""; onDone: v => board.setPin(i.f.id, "title", v) }
            Rectangle { width: parent.width; height: Math.max(110, note.implicitHeight + 16); radius: Theme.radiusSm; color: note.activeFocus ? "#b8101920" : "#13ffffff"; border { width: 1; color: note.activeFocus ? Theme.colorFocusRing : "transparent" }
                TextEdit { id: note; anchors { fill: parent; margins: 8 } wrapMode: TextEdit.Wrap; color: Theme.colorTextPrimary; font { family: Theme.fontFamily; pixelSize: 13 } selectByMouse: true; selectionColor: Qt.alpha(Theme.colorAccent, 0.45)
                    property string pin: i.f.kind === "pin" ? i.f.id : ""
                    onPinChanged: text = i.f.text || ""
                    onTextChanged: if (activeFocus && pin && text !== i.f.text) board.setPin(pin, "text", text)
                    Keys.onEscapePressed: win.calm()
                    Txt { visible: parent.text === ""; text: qsTr("Nur du siehst das."); color: Theme.colorTextTertiary } } }
            Btn { small: true; kind: "danger"; glyph: "trash"; text: qsTr("Löschen"); onHit: board.removeSel() } }
    }
}
