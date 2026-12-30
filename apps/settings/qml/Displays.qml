// Seite „Anzeige“, Teil Bildschirme: Anordnung per Ziehen, Auflösung, Bildwiederholrate,
// Drehung, Hauptbildschirm und „Identifizieren“. Alles läuft über nocta-ctl outputs → die
// Compositor-IPC (outputs.rs). Änderungen sind zuerst nur hier vorgemerkt; „Übernehmen“
// schickt sie als Probe. Ohne „Beibehalten“ stellt der Compositor nach 15 s selbst den alten
// Zustand wieder her – auch wenn diese App dann nicht mehr läuft.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: d
    spacing: Theme.spacingLg

    // Seite sichtbar? Beim Verlassen endet „Identifizieren“.
    property bool active: false
    property var outs: []          // Antwort des Compositors
    property var pend: ({})        // name → {mode, transform, x, y, primary}
    property string sel: ""
    property bool available: false
    property string error: ""
    property int trialLeft: 0      // Sekunden bis zum Zurücksetzen (0 = keine Probe)
    property bool identify: false
    property string span: "size"   // Maus zwischen Bildschirmen: size, equal, pixels
    readonly property bool dirty: {
        for (const o of outs) {
            const p = pend[o.name]
            if (!p) continue
            if (p.x !== o.x || p.y !== o.y || p.transform !== o.transform || p.primary !== o.primary || p.vrr !== !!o.vrr) return true
            if (o.mode && (p.mode.width !== o.mode.width || p.mode.height !== o.mode.height || p.mode.refresh !== o.mode.refresh)) return true
        }
        return false
    }

    function reload() {
        const r = ctl.run(["outputs"])
        available = !!r.ok
        if (!r.ok) { outs = []; error = r.error || ""; return }
        error = ""
        outs = r.outputs
        identify = !!r.identify
        span = r.span || "size"
        trialLeft = r.trial ? Math.ceil(r.trial) : 0
        const p = {}
        for (const o of outs)
            p[o.name] = { mode: o.mode, transform: o.transform, x: o.x, y: o.y, primary: o.primary, vrr: !!o.vrr }
        pend = p
        if (!outs.some(o => o.name === sel)) sel = outs.length ? outs[0].name : ""
        night = ctl.run(["night"])
        projection = ctl.run(["project"])
    }
    // Bildschirme umschalten wie mit Super+P (projection.rs im Compositor)
    property var projection: ({})
    readonly property int connected: projection.connected ? projection.connected.length : 0
    function setProjection(mode) {
        const r = ctl.run(["project", mode])
        reload()
        if (!r.ok) error = r.error || qsTr("Umschalten ging nicht")
    }
    // Mit Super+P umgeschaltet oder vom Compositor zurückgeschaltet, während die Seite offen ist
    Timer {
        running: d.active && d.available && d.trialLeft === 0 && !d.dirty; interval: 2000; repeat: true
        onTriggered: {
            const r = ctl.run(["project"])
            if (r.ok && (r.mode !== d.projection.mode || r.connected.length !== d.connected)) d.reload()
        }
    }
    property var night: ({})
    function setNight(obj) {
        const r = ctl.run(["night", JSON.stringify(obj)])
        if (r.ok) night = r
        else error = r.error || qsTr("Nachtlicht nicht setzbar")
    }
    // Zeitauswahl in halben Stunden
    readonly property var halfHours: {
        const l = []
        for (let m = 0; m < 24 * 60; m += 30) {
            const v = String(Math.floor(m / 60)).padStart(2, "0") + ":" + String(m % 60).padStart(2, "0")
            l.push({ value: v, label: qsTr("%1 Uhr").arg(v) })
        }
        return l
    }
    onActiveChanged: {
        if (active) reload()
        else if (identify) setIdentify(false)
    }
    Component.onCompleted: if (active) reload()
    Component.onDestruction: if (identify) ctl.run(["outputs", "identify", "off"])

    function setIdentify(on) {
        const r = ctl.run(["outputs", "identify", on ? "on" : "off"])
        identify = on && !!r.ok
    }

    function outByName(n) { for (const o of outs) if (o.name === n) return o; return null }
    function rotated(t) { return t === "90" || t === "270" || t === "flipped-90" || t === "flipped-270" }
    // Logische Größe mit vorgemerktem Modus und Drehung
    function sizeOf(n) {
        const p = pend[n]
        if (!p || !p.mode) return { w: 0, h: 0 }
        const scale = (outByName(n) || {}).scale || 1
        const w = Math.round(p.mode.width / scale), h = Math.round(p.mode.height / scale)
        return rotated(p.transform) ? { w: h, h: w } : { w: w, h: h }
    }
    function rectOf(n) { const p = pend[n], s = sizeOf(n); if (!p) return { x: 0, y: 0, w: 0, h: 0 }; return { x: p.x, y: p.y, w: s.w, h: s.h } }

    // Gezeichnet werden die Bildschirme so groß, wie sie wirklich sind (crossing.rs im Compositor
    // rechnet genauso): Längen in Millimetern, der Hauptbildschirm gibt den Maßstab vor. Lage und
    // Nachbarn kommen aus der Pixel-Anordnung. `null`: Größe unbekannt, dann zählen Pixel.
    function mmOf(n) {
        const o = outByName(n), p = pend[n]
        if (!o || !p || !o.size_mm || !(o.size_mm[0] > 0) || !(o.size_mm[1] > 0)) return null
        return rotated(p.transform) ? { w: o.size_mm[1], h: o.size_mm[0] } : { w: o.size_mm[0], h: o.size_mm[1] }
    }
    readonly property var drawn: {
        const flat = {}
        for (const o of outs) flat[o.name] = rectOf(o.name)
        const mm = {}
        for (const o of outs) mm[o.name] = mmOf(o.name)
        if (span === "pixels" || outs.length < 2) return flat
        const first = outs.find(o => pend[o.name] && pend[o.name].primary) || outs[0]
        if (span === "size" && outs.some(o => !mm[o.name])) return flat
        const done = {}
        done[first.name] = flat[first.name]
        const unit = mm[first.name] ? flat[first.name].h / mm[first.name].h : 0
        // Länge an der gemeinsamen Kante; bis 10 % Unterschied gelten sie als gleich lang
        const len = (own, near) => span === "equal" || Math.abs(own - near) <= 0.1 * Math.max(own, near) ? near : own
        const along = (a0, al, b0, bl, p0, pl, l) => {
            if (Math.abs(a0 - b0) <= 2) return p0
            if (Math.abs(a0 + al - b0 - bl) <= 2) return p0 + pl - l
            if (Math.abs(2 * a0 + al - 2 * b0 - bl) <= 2) return p0 + (pl - l) / 2
            return Math.abs(pl - l) < 1 ? p0 : p0 + (b0 - a0) / al * pl
        }
        const queue = [first.name]
        while (queue.length) {
            const k = queue.shift(), a = flat[k], p = done[k]
            for (const o of outs) {
                const n = o.name, b = flat[n]
                if (done[n]) continue
                const beside = a.y < b.y + b.h && b.y < a.y + a.h && (b.x === a.x + a.w || b.x + b.w === a.x)
                const stacked = a.x < b.x + b.w && b.x < a.x + a.w && (b.y === a.y + a.h || b.y + b.h === a.y)
                if (!beside && !stacked) continue
                let w = mm[n] && unit ? mm[n].w * unit : b.w, h = mm[n] && unit ? mm[n].h * unit : b.h
                const f = beside ? len(h, p.h) / h : len(w, p.w) / w
                w *= f; h *= f
                done[n] = beside
                    ? { x: b.x >= a.x + a.w ? p.x + p.w : p.x - w, y: along(a.y, a.h, b.y, b.h, p.y, p.h, h), w: w, h: h }
                    : { x: along(a.x, a.w, b.x, b.w, p.x, p.w, w), y: b.y >= a.y + a.h ? p.y + p.h : p.y - h, w: w, h: h }
                queue.push(n)
            }
        }
        // Mehrere über Eck können sich dabei überlappen: dann lieber die Pixel zeigen
        const names = Object.keys(done)
        const clash = names.some((m, i) => names.slice(i + 1).some(n => {
            const a = done[m], b = done[n]
            return a.x + 1 < b.x + b.w && b.x + 1 < a.x + a.w && a.y + 1 < b.y + b.h && b.y + 1 < a.y + a.h
        }))
        return clash || names.length < outs.length ? flat : done
    }
    // Losgelassene Kachel (Lage in der Zeichnung) → Stelle in der Pixel-Anordnung
    function dropped(n, x, y) {
        const me = drawn[n], flat = sizeOf(n)
        let best = null, bestD = Infinity
        for (const o of outs) {
            if (o.name === n) continue
            const r = drawn[o.name], q = rectOf(o.name)
            // Wie weit entlang der Kante: 0 bündig am Anfang, 1 bündig am Ende
            const to = (v, r0, rl, ml, q0, ql, fl) => {
                const tol = Math.max(rl, ml) * 0.06
                if (Math.abs(rl - ml) < 1 || Math.abs(v - r0) < tol) return q0
                if (Math.abs(v - (r0 + rl - ml)) < tol) return q0 + ql - fl
                if (Math.abs(v - (r0 + (rl - ml) / 2)) < tol) return Math.round(q0 + (ql - fl) / 2)
                return Math.round(Math.min(Math.max(q0 + (v - r0) / rl * ql, q0 - fl + 1), q0 + ql - 1))
            }
            const cy = Math.min(Math.max(y, r.y - me.h + 1), r.y + r.h - 1), cx = Math.min(Math.max(x, r.x - me.w + 1), r.x + r.w - 1)
            const fy = to(y, r.y, r.h, me.h, q.y, q.h, flat.h), fx = to(x, r.x, r.w, me.w, q.x, q.w, flat.w)
            for (const c of [
                { d: [r.x + r.w, cy], x: q.x + q.w, y: fy }, { d: [r.x - me.w, cy], x: q.x - flat.w, y: fy },
                { d: [cx, r.y + r.h], x: fx, y: q.y + q.h }, { d: [cx, r.y - me.h], x: fx, y: q.y - flat.h }
            ]) {
                const mine = { x: c.x, y: c.y, w: flat.w, h: flat.h }
                if (outs.some(z => z.name !== n && overlaps(mine, rectOf(z.name)))) continue
                const dd = Math.hypot(c.d[0] - x, c.d[1] - y)
                if (dd < bestD) { bestD = dd; best = { x: c.x, y: c.y } }
            }
        }
        return best || rectOf(n)
    }
    // Gleich groß wie auf dem Hauptbildschirm: Leiste und Dock nach Pixeln je Millimeter
    function matchUi(n) {
        const m = outs.find(o => o.primary), o = outByName(n)
        if (!m || !o || m.name === n || !mmOf(n) || !mmOf(m.name)) return 0
        const dens = (x) => sizeOf(x).h / mmOf(x).h
        const want = (m.ui || 1) * dens(n) / dens(m.name)
        return (o.ui_steps || []).reduce((a, b) => Math.abs(b - want) < Math.abs(a - want) ? b : a, 1)
    }
    // Dasselbe für den Zoom: Text und Fenster in echt so groß wie auf dem Hauptbildschirm
    function matchZoom(n) {
        const m = outs.find(o => o.primary), o = outByName(n)
        if (!m || !o || m.name === n || !mmOf(n) || !mmOf(m.name)) return 0
        const dens = (x) => sizeOf(x).h * (outByName(x).scale || 1) / mmOf(x).h
        const want = (m.scale || 1) * dens(n) / dens(m.name)
        return (o.scales || []).reduce((a, b) => Math.abs(b - want) < Math.abs(a - want) ? b : a, 1)
    }
    function overlaps(a, b) { return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h }

    // Bildschirm `n` an die nächstgelegene Kante eines anderen setzen (gewünschte Lage x, y).
    // Kanten innerhalb von 4 % werden bündig ausgerichtet. Keine Überlappung.
    function snapped(n, x, y) {
        const me = sizeOf(n)
        let best = null, bestD = Infinity
        for (const o of outs) {
            if (o.name === n) continue
            const r = rectOf(o.name)
            const tol = Math.max(r.w, r.h) * 0.04
            const alignY = (cy) => {
                for (const v of [r.y, r.y + r.h - me.h, r.y + (r.h - me.h) / 2]) if (Math.abs(cy - v) < tol) return Math.round(v)
                return Math.round(Math.min(Math.max(cy, r.y - me.h + 1), r.y + r.h - 1))
            }
            const alignX = (cx) => {
                for (const v of [r.x, r.x + r.w - me.w, r.x + (r.w - me.w) / 2]) if (Math.abs(cx - v) < tol) return Math.round(v)
                return Math.round(Math.min(Math.max(cx, r.x - me.w + 1), r.x + r.w - 1))
            }
            const cands = [
                { x: r.x + r.w, y: alignY(y) }, { x: r.x - me.w, y: alignY(y) },
                { x: alignX(x), y: r.y + r.h }, { x: alignX(x), y: r.y - me.h }
            ]
            for (const c of cands) {
                const mine = { x: c.x, y: c.y, w: me.w, h: me.h }
                if (outs.some(q => q.name !== n && overlaps(mine, rectOf(q.name)))) continue
                const dd = Math.hypot(c.x - x, c.y - y)
                if (dd < bestD) { bestD = dd; best = c }
            }
        }
        return best || { x: Math.round(x), y: Math.round(y) }
    }
    function setPend(n, key, v) {
        const p = Object.assign({}, pend)
        p[n] = Object.assign({}, p[n])
        p[n][key] = v
        if (key === "primary" && v) for (const k in p) if (k !== n) { p[k] = Object.assign({}, p[k]); p[k].primary = false }
        pend = p
        // Größe geändert: die anderen Bildschirme wieder anlegen
        if (key === "mode" || key === "transform") resnap(n)
    }
    function resnap(fixed) {
        for (const o of outs) {
            if (o.name === fixed) continue
            const r = rectOf(o.name)
            const s = snapped(o.name, r.x, r.y)
            const p = Object.assign({}, pend); p[o.name] = Object.assign({}, p[o.name], { x: s.x, y: s.y }); pend = p
        }
    }
    function apply() {
        const list = outs.map(o => ({ name: o.name, mode: pend[o.name].mode, x: pend[o.name].x, y: pend[o.name].y,
                                      transform: pend[o.name].transform, primary: pend[o.name].primary, vrr: pend[o.name].vrr }))
        const r = ctl.run(["outputs", "apply", JSON.stringify(list)])
        if (!r.ok) { error = r.error || qsTr("Übernehmen fehlgeschlagen"); return }
        reload()
    }
    // Zoom eines Bildschirms: gilt sofort, der Compositor rückt die anderen passend zurecht
    function setZoom(n, v) {
        const r = ctl.run(["outputs", "zoom", n, v])
        reload()
        if (!r.ok) error = r.error || qsTr("Zoom ließ sich nicht ändern")
    }
    // Größe von Leiste und Dock auf einem Bildschirm; sie zeichnen sich dafür neu
    function setUi(n, v) {
        const r = ctl.run(["outputs", "ui", n, v])
        reload()
        if (!r.ok) error = r.error || qsTr("Größe ließ sich nicht ändern")
    }
    function setSpan(v) {
        const r = ctl.run(["outputs", "span", v])
        reload()
        if (!r.ok) error = r.error || qsTr("Übergang ließ sich nicht ändern")
    }
    function confirm() { ctl.run(["outputs", "confirm"]); reload() }
    function revertNow() { ctl.run(["outputs", "revert"]); reload() }

    // Countdown der Probe; danach Zustand neu lesen (der Compositor hat zurückgesetzt)
    Timer {
        running: d.trialLeft > 0; interval: 1000; repeat: true
        onTriggered: { d.trialLeft -= 1; if (d.trialLeft <= 0) Qt.callLater(d.reload) }
    }

    // Kleiner Knopf: zoomt beim Überfahren, Füllung steigt von unten (DESIGN.md)
    component Btn: Item {
        id: b
        property string text
        property bool primary: false
        signal clicked()
        implicitWidth: bt.implicitWidth + 2 * Theme.spacingLg; implicitHeight: 32
        opacity: enabled ? 1 : 0.45
        scale: bm.pressed ? 0.97 : bm.containsMouse ? 1.04 : 1
        Behavior on scale { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
        Rectangle {
            anchors.fill: parent; radius: Theme.radiusMd; clip: true
            color: b.primary ? Theme.colorAccent : Qt.rgba(1, 1, 1, 0.07)
            border.width: b.primary ? 0 : 1; border.color: Theme.colorEdgeLightSoft
            Rectangle {
                anchors.bottom: parent.bottom; width: parent.width; radius: parent.radius
                // nie flacher als die Rundung, sonst ragen ihre Ecken über den runden Rand
                height: bm.containsMouse ? parent.height : 2 * parent.radius
                opacity: bm.containsMouse ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
                Behavior on height { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                color: b.primary ? Theme.colorAccentHover : Qt.rgba(1, 1, 1, 0.08)
            }
        }
        Text {
            id: bt; anchors.centerIn: parent; text: b.text
            color: b.primary ? Theme.colorTextOnAccent : Theme.colorTextPrimary
            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold
        }
        MouseArea { id: bm; anchors.fill: parent; hoverEnabled: true; enabled: b.enabled; cursorShape: Qt.PointingHandCursor; onClicked: b.clicked() }
    }

    Text {
        visible: !d.available
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: qsTr("Bildschirme lassen sich nur innerhalb der Nocta-Sitzung einstellen") + (d.error ? " (" + d.error + ")." : ".")
        color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    // Probe läuft: beibehalten oder zurück
    Rectangle {
        visible: d.trialLeft > 0
        Layout.fillWidth: true; implicitHeight: 64
        radius: Theme.radiusLg; color: Theme.colorAccentSubtle; border.width: 1; border.color: Theme.colorAccent
        RowLayout {
            anchors.fill: parent; anchors.leftMargin: Theme.spacingLg; anchors.rightMargin: Theme.spacingLg; spacing: Theme.spacingMd
            ColumnLayout {
                spacing: 2
                Text { text: qsTr("Einstellungen beibehalten?"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: Font.DemiBold }
                Row {
                    spacing: 0
                    Text { text: qsTr("Ohne Bestätigung zurück in "); color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
                    // Rollende Ziffer (DESIGN.md): neue Zahl rollt von oben herein
                    Item {
                        width: num.implicitWidth; height: num.implicitHeight; clip: true
                        Text {
                            id: num; text: d.trialLeft; color: Theme.colorTextPrimary
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1; font.weight: Font.DemiBold
                            onTextChanged: roll.restart()
                        }
                        NumberAnimation { id: roll; target: num; property: "y"; from: -num.height * 0.8; to: 0; duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring }
                    }
                    Text { text: " s"; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1 }
                }
            }
            Item { Layout.fillWidth: true }
            Btn { text: qsTr("Zurücksetzen"); onClicked: d.revertNow() }
            Btn { text: qsTr("Beibehalten"); primary: true; onClicked: d.confirm() }
        }
    }

    NGroup {
        visible: d.available
        title: qsTr("Bildschirme")
        NRow {
            visible: d.connected > 1
            title: qsTr("Mehrere Bildschirme")
            subtitle: qsTr("Schneller geht es mit Super+P.")
            NSelect {
                enabled: d.trialLeft === 0
                model: [{ value: "internal", label: qsTr("Nur Hauptbildschirm") }, { value: "mirror", label: qsTr("Duplizieren") },
                        { value: "extend", label: qsTr("Erweitern") },
                        { value: "external", label: d.connected > 2 ? qsTr("Ohne Hauptbildschirm") : qsTr("Nur zweiter Bildschirm") }]
                current: d.projection.mode || "extend"
                onPicked: (v) => d.setProjection(v)
            }
        }
        // Anordnung: Kacheln maßstäblich, ziehen zum Verschieben (rastet an Kanten ein)
        Item {
            id: arena
            Layout.fillWidth: true
            implicitHeight: 230
            readonly property var box: {
                let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity
                for (const o of d.outs) {
                    const r = d.drawn[o.name] || d.rectOf(o.name)
                    x0 = Math.min(x0, r.x); y0 = Math.min(y0, r.y); x1 = Math.max(x1, r.x + r.w); y1 = Math.max(y1, r.y + r.h)
                }
                return isFinite(x0) ? { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } : { x: 0, y: 0, w: 1, h: 1 }
            }
            // Maßstab mit Platz zum Ziehen; ändert sich während des Ziehens nicht
            property real f: 1
            property bool dragging: false
            function fit() { if (!dragging) f = Math.min((width - 120) / Math.max(box.w, 1), (height - 60) / Math.max(box.h, 1)) }
            onBoxChanged: fit()
            onWidthChanged: fit()
            readonly property real ox: (width - box.w * f) / 2 - box.x * f
            readonly property real oy: (height - box.h * f) / 2 - box.y * f

            Repeater {
                model: d.outs
                delegate: Item {
                    id: tile
                    required property var modelData
                    readonly property string n: modelData.name
                    readonly property var r: d.drawn[n] || d.rectOf(n)
                    readonly property bool isSel: d.sel === n
                    readonly property bool hov: tm.containsMouse
                    x: tm.drag.active ? x : arena.ox + r.x * arena.f
                    y: tm.drag.active ? y : arena.oy + r.y * arena.f
                    width: r.w * arena.f; height: r.h * arena.f
                    Behavior on x { enabled: !tm.drag.active; NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    Behavior on y { enabled: !tm.drag.active; NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    Behavior on width { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    Behavior on height { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    z: tm.drag.active ? 2 : isSel ? 1 : 0
                    // Schweben: ausgewählt/gezogen hebt sich die Kachel mit weichem Schatten
                    property real lift: tm.drag.active ? 1 : hov ? 0.7 : isSel ? 0.5 : 0
                    Behavior on lift { NumberAnimation { duration: Theme.durationHover; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                    Repeater {
                        model: [{ o: 2, b: 0.18 }, { o: 6, b: 0.12 }, { o: 12, b: 0.07 }]
                        Rectangle {
                            required property var modelData
                            x: -modelData.o * tile.lift / 2; y: modelData.o * tile.lift
                            width: tile.width + modelData.o * tile.lift; height: tile.height + modelData.o * tile.lift / 2
                            radius: Theme.radiusMd + modelData.o / 2
                            color: Qt.rgba(0, 0, 0, modelData.b * tile.lift)
                        }
                    }
                    Rectangle {
                        anchors.fill: parent
                        anchors.topMargin: -3 * tile.lift; anchors.bottomMargin: 3 * tile.lift
                        radius: Theme.radiusMd; clip: true
                        color: Qt.rgba(1, 1, 1, 0.08)
                        border.width: tile.isSel ? 2 : 1
                        border.color: tile.isSel ? Theme.colorAccent : Theme.colorEdgeLight
                        Behavior on border.color { ColorAnimation { duration: Theme.durationHover } }
                        // Auswahl füllt sich von links (gleicher Radius; ein großer Kreis mit clip
                        // füllte die Ecken außerhalb der Rundung)
                        Rectangle {
                            height: parent.height; radius: parent.radius
                            width: tile.isSel ? parent.width : 2 * parent.radius
                            opacity: tile.isSel ? 1 : 0
                            Behavior on width { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeOut } }
                            Behavior on opacity { NumberAnimation { duration: Theme.durationNormal } }
                            color: Theme.colorAccentSubtle
                        }
                        Column {
                            anchors.centerIn: parent; spacing: 0
                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: tile.modelData.number || ""
                                color: d.pend[tile.n] && d.pend[tile.n].primary ? Theme.colorAccent : Theme.colorTextPrimary
                                font.family: Theme.fontFamily; font.pixelSize: Math.min(40, tile.height * 0.4); font.weight: Font.DemiBold
                            }
                            Text {
                                visible: tile.height > 70
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: tile.n; color: Theme.colorTextTertiary
                                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                            }
                        }
                    }
                    MouseArea {
                        id: tm
                        anchors.fill: parent; hoverEnabled: true
                        cursorShape: d.outs.length > 1 ? (pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor) : Qt.PointingHandCursor
                        drag.target: d.outs.length > 1 ? tile : null
                        drag.threshold: 4
                        onPressed: { d.sel = tile.n; arena.dragging = true }
                        onReleased: {
                            arena.dragging = false
                            if (!drag.active && tile.x === arena.ox + tile.r.x * arena.f) return
                            const s = d.dropped(tile.n, (tile.x - arena.ox) / arena.f, (tile.y - arena.oy) / arena.f)
                            const p = Object.assign({}, d.pend); p[tile.n] = Object.assign({}, p[tile.n], { x: s.x, y: s.y }); d.pend = p
                            arena.fit()
                        }
                    }
                }
            }
            Text {
                anchors.bottom: parent.bottom; anchors.bottomMargin: Theme.spacingSm; anchors.horizontalCenter: parent.horizontalCenter
                visible: d.outs.length > 1
                text: qsTr("Zum Anordnen ziehen"); color: Theme.colorTextTertiary
                font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
            }
            Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.colorDivider }
        }
        NRow {
            visible: d.outs.length > 1
            title: qsTr("Maus zwischen Bildschirmen")
            subtitle: d.span === "pixels" ? qsTr("Es zählen nur die Pixel. Ein Bildschirm mit weniger Zeilen gilt als niedriger.")
                : d.span === "equal" ? qsTr("Benachbarte Bildschirme gelten als gleich hoch, egal wie viele Pixel sie haben.")
                : d.outs.some(o => !d.mmOf(o.name)) ? qsTr("Ein Bildschirm verrät seine Größe nicht. Stehen sie gleich hoch, wähle „Immer gleich hoch“.")
                : qsTr("Die Maus kommt auf der Höhe an, auf der sie hinausgefahren ist.")
            NSelect {
                model: [{ value: "size", label: qsTr("Nach echter Größe") }, { value: "equal", label: qsTr("Immer gleich hoch") },
                        { value: "pixels", label: qsTr("Nach Pixeln") }]
                current: d.span
                onPicked: (v) => d.setSpan(v)
            }
        }
        NRow {
            title: qsTr("Bildschirme identifizieren")
            subtitle: qsTr("Zeigt auf jedem Bildschirm seine Nummer, bis du es ausschaltest oder die Seite verlässt.")
            NSwitch { checked: d.identify; onToggled: d.setIdentify(checked) }
        }
    }

    NGroup {
        id: one
        visible: d.available && !!d.pend[d.sel]
        title: d.outs.length > 1 ? qsTr("Bildschirm ") + ((d.outByName(d.sel) || {}).number || "") + " · " + d.sel : d.sel
        readonly property var o: d.outByName(d.sel) || ({ modes: [] })
        readonly property var p: d.pend[d.sel] || ({ mode: { width: 0, height: 0, refresh: 0 } })
        NRow {
            title: qsTr("Auflösung")
            NSelect {
                model: {
                    const seen = {}, list = []
                    for (const m of one.o.modes) {
                        const k = m.width + "x" + m.height
                        if (seen[k]) continue
                        seen[k] = true
                        const pref = one.o.modes.some(x => x.preferred && x.width === m.width && x.height === m.height)
                        list.push({ value: k, label: m.width + " × " + m.height + (pref ? qsTr("  (empfohlen)") : "") })
                    }
                    return list
                }
                current: one.p.mode ? one.p.mode.width + "x" + one.p.mode.height : ""
                onPicked: (v) => {
                    const [w, h] = v.split("x").map(Number)
                    const same = one.o.modes.filter(m => m.width === w && m.height === h)
                    // Bisherige Rate behalten, wenn möglich, sonst die höchste
                    const keep = same.find(m => Math.abs(m.refresh - one.p.mode.refresh) < 500)
                    const m = keep || same.reduce((a, b) => b.refresh > a.refresh ? b : a)
                    d.setPend(d.sel, "mode", { width: m.width, height: m.height, refresh: m.refresh })
                }
            }
        }
        NRow {
            title: qsTr("Zoom")
            subtitle: d.dirty || d.trialLeft > 0 ? qsTr("Erst die Änderungen übernehmen oder verwerfen.")
                : qsTr("Größe von Text, Fenstern, Leiste und Dock") + (d.outs.length > 1 ? qsTr(" auf diesem Bildschirm.") : ".")
            NSelect {
                readonly property real same: d.matchZoom(d.sel)
                enabled: !d.dirty && d.trialLeft === 0
                // Kein Wert, bei dem kaum noch etwas auf den Bildschirm passt (und man nicht zurückfindet)
                model: (one.o.scales || []).filter(s => s === 1 || s === one.o.scale
                        || Math.min(one.p.mode.width, one.p.mode.height) / s >= 600)
                    .map(s => ({ value: String(s), label: Math.round(s * 100) + " %"
                        + (s === same ? qsTr("  (wie Hauptbildschirm)") : s === 1 ? qsTr("  (normal)") : "") }))
                current: String(one.o.scale || 1)
                onPicked: (v) => d.setZoom(d.sel, v)
            }
        }
        NRow {
            title: qsTr("Leiste und Dock")
            subtitle: qsTr("Nur die Größe von Leiste, Insel und Dock. Programme bleiben, wie sie sind.")
            NSelect {
                readonly property real same: d.matchUi(d.sel)
                enabled: d.trialLeft === 0
                model: (one.o.ui_steps || []).map(s => ({ value: String(s), label: Math.round(s * 100) + " %"
                    + (s === same ? qsTr("  (wie Hauptbildschirm)") : s === 1 ? qsTr("  (normal)") : "") }))
                current: String(one.o.ui || 1)
                onPicked: (v) => d.setUi(d.sel, v)
            }
        }
        NRow {
            title: qsTr("Bildwiederholrate")
            NSelect {
                model: one.o.modes.filter(m => one.p.mode && m.width === one.p.mode.width && m.height === one.p.mode.height)
                    .map(m => ({ value: String(m.refresh), label: (m.refresh / 1000).toFixed(m.refresh % 1000 === 0 ? 0 : 2).replace(".", Qt.locale().decimalPoint) + qsTr(" Hz") }))
                current: one.p.mode ? String(one.p.mode.refresh) : ""
                onPicked: (v) => d.setPend(d.sel, "mode", { width: one.p.mode.width, height: one.p.mode.height, refresh: Number(v) })
            }
        }
        NRow {
            title: qsTr("Ausrichtung")
            NSelect {
                model: [{ value: "normal", label: qsTr("Querformat") }, { value: "90", label: qsTr("Hochformat") },
                        { value: "180", label: qsTr("Querformat (gedreht)") }, { value: "270", label: qsTr("Hochformat (gedreht)") }]
                current: one.p.transform || "normal"
                onPicked: (v) => d.setPend(d.sel, "transform", v)
            }
        }
        NRow {
            title: qsTr("Variable Bildwiederholrate")
            subtitle: one.o.vrr_support === "unsupported" ? qsTr("Wird von diesem Bildschirm oder Anschluss nicht unterstützt.")
                : one.o.vrr_support === "modeset" ? qsTr("Gegen Ruckeln und Zerreißen in Spielen. Beim Umschalten wird der Bildschirm kurz schwarz.")
                : qsTr("Gegen Ruckeln und Zerreißen in Spielen und Videos.")
            NSwitch {
                enabled: one.o.vrr_support !== undefined && one.o.vrr_support !== "unsupported"
                checked: !!one.p.vrr
                onToggled: d.setPend(d.sel, "vrr", checked)
            }
        }
        NRow {
            title: qsTr("Hauptbildschirm"); divider: false
            subtitle: d.outs.length < 2 ? qsTr("Nur ein Bildschirm angeschlossen") : qsTr("Neue Fenster öffnen sich hier.")
            NSwitch {
                enabled: d.outs.length > 1 && !one.p.primary
                checked: !!one.p.primary
                onToggled: if (checked) d.setPend(d.sel, "primary", true)
            }
        }
    }

    RowLayout {
        visible: d.available
        Layout.fillWidth: true; spacing: Theme.spacingMd
        Text {
            Layout.fillWidth: true; wrapMode: Text.Wrap
            text: d.error
            visible: d.error !== ""
            color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
        }
        Item { Layout.fillWidth: true; visible: d.error === "" }
        Btn { text: qsTr("Verwerfen"); enabled: d.dirty; onClicked: d.reload() }
        Btn { text: qsTr("Übernehmen"); primary: true; enabled: d.dirty && d.trialLeft === 0; onClicked: d.apply() }
    }

    NGroup {
        visible: d.available && d.night.ok === true
        title: qsTr("Nachtlicht")
        readonly property bool ok: d.night.supported === true
        NRow {
            title: qsTr("Nachtlicht")
            subtitle: d.night.supported ? qsTr("Wärmere Farben schonen abends die Augen.") : qsTr("Diese Grafik kann ihre Farbtabelle nicht ändern (z. B. in manchen virtuellen Maschinen).")
            NSwitch { enabled: !!d.night.supported; checked: !!d.night.on; onToggled: d.setNight({ on: checked }) }
        }
        NRow {
            title: qsTr("Farbtemperatur")
            subtitle: (d.night.temperature || 0) + " K"
            NSlider {
                id: kel
                enabled: !!d.night.supported && !!d.night.on
                // links wärmer, rechts kühler
                from: d.night.min || 1900; to: 6000
                value: d.night.temperature || 3800
                onMoved: kelSet.restart()
                Timer { id: kelSet; interval: 120; onTriggered: d.setNight({ temperature: Math.round(kel.value / 100) * 100 }) }
            }
        }
        NRow {
            title: qsTr("Zeitplan"); divider: !!d.night.from
            NSelect {
                enabled: !!d.night.supported && !!d.night.on
                model: [{ value: "always", label: qsTr("Immer") }, { value: "times", label: qsTr("Zu festen Zeiten") }]
                current: d.night.from ? "times" : "always"
                onPicked: (v) => d.setNight(v === "always" ? { schedule: null } : { from: "20:00", to: "07:00" })
            }
        }
        NRow {
            visible: !!d.night.from
            title: qsTr("Von")
            NSelect { enabled: !!d.night.supported && !!d.night.on; model: d.halfHours; current: d.night.from || ""; onPicked: (v) => d.setNight({ from: v, to: d.night.to }) }
        }
        NRow {
            visible: !!d.night.from
            title: qsTr("Bis"); divider: false
            NSelect { enabled: !!d.night.supported && !!d.night.on; model: d.halfHours; current: d.night.to || ""; onPicked: (v) => d.setNight({ from: d.night.from, to: v }) }
        }
    }
}
