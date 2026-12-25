// Systemklänge (D-062): je Aktion ein/aus, Ton (mitgeliefert oder eigene Datei) und Lautstärke.
// Daten und Änderungen über `nocta-ctl sound`; eigene Dateien wählt SoundPicker.qml.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var st: null
    // Fläche, auf der sich die Dateiauswahl öffnet (ganzes Fenster)
    property Item overlay: null
    property string message: ""
    property bool failed: false
    property string pickFor: ""
    readonly property string pickEntry: "datei"
    spacing: 16

    // Aktionen und Gruppen stehen fest; nur die Werte ändern sich, damit Regler nicht neu entstehen
    property var groups: []
    property var knobs: []
    readonly property bool mixing: !!st && st.style === "mix"
    // Diesen Klang spielt der Mischer nach jeder Änderung
    property string sample: "notification"
    readonly property var byId: { const m = {}; for (const e of (st ? st.events : [])) m[e.id] = e; return m }

    function take(r) {
        if (!r || !r.ok) { say((r && r.error) || qsTr("nocta-ctl antwortet nicht"), true); return false; }
        if (r.events) {
            st = r;
            if (groups.length === 0) {
                const g = [];
                for (const e of r.events) {
                    if (g.length === 0 || g[g.length - 1].name !== e.group) g.push({ name: e.group, ids: [] });
                    g[g.length - 1].ids.push(e.id);
                }
                groups = g;
                knobs = r.mix.map(k => k.id);
            }
        }
        return true;
    }
    function refresh() { take(ctl.run(["sound"])) }
    function set(args) { return take(ctl.run(["sound", "set"].concat(args))) }
    function mixSet(what, value) { if (set(["all", "mix", what, String(value)])) ctl.play(["sound", "preview", sample]) }
    function say(text, bad) { message = text; failed = !!bad }
    function pct(v) { return Math.round(v * 100) + " %" }
    function nameOf(id) { return byId[id] ? byId[id].name : "" }
    function choices(id) {
        if (!st) return [];
        const out = [{ value: "builtin:" + id, label: qsTr("Nocta-Klang") }, { value: pickEntry, label: qsTr("Eigene Datei wählen …") }];
        for (const n of st.own) out.push({ value: "own:" + n, label: n });
        for (const e of st.events) if (e.id !== id) out.push({ value: "builtin:" + e.id, label: qsTr("Nocta: ") + e.name });
        return out;
    }
    function pick(id) { say(""); pickFor = id; picker.open() }
    onActiveChanged: { if (active) refresh(); else ctl.play([]) }

    Connections {
        target: ctl
        function onDone(tag, r) {
            if (tag === "play" && !r.ok) { if (picker.visible) picker.error = r.error; else page.say(r.error, true); }
            if (tag !== "sound-import") return;
            picker.busy = false;
            if (!r.ok) { picker.error = r.error; return; }
            picker.close();
            const id = page.pickFor;
            const ok = id === "" ? (page.refresh(), true) : page.set([id, "source", r.source]);
            if (!ok) return;
            page.say((id === "" ? qsTr("„") + r.name + qsTr("“ ist jetzt bei jeder Aktion wählbar.") : page.nameOf(id) + qsTr(" spielt jetzt „") + r.name + qsTr("“."))
                     + (r.cut ? qsTr(" Die Datei war lang, es zählen die ersten ") + page.st.max_seconds + qsTr(" Sekunden.") : ""));
            if (id !== "") ctl.play(["sound", "preview", id]);
        }
    }
    SoundPicker {
        id: picker
        parent: page.overlay
        anchors.fill: parent
        formats: page.st ? page.st.formats : []
        title: page.pickFor === "" ? qsTr("Klang hinzufügen") : qsTr("Klang für „") + page.nameOf(page.pickFor) + qsTr("“")
        onChosen: (path) => { busy = true; ctl.play([]); ctl.runAsync("sound-import", ["sound", "import", path]) }
        onListen: (path) => ctl.play(["sound", "try", path])
        onClosed: { ctl.play([]); page.refresh() }
    }

    NGroup {
        Layout.fillWidth: true
        NRow {
            title: qsTr("Systemklänge")
            subtitle: qsTr("Schaltet alle Klänge auf einmal ein oder aus")
            NSwitch { checked: !!page.st && page.st.on; onToggled: page.set(["all", checked ? "on" : "off"]) }
        }
        NRow {
            title: qsTr("Klangstil")
            subtitle: page.mixing ? qsTr("Mit den Reglern unten stellst du alle Nocta-Klänge selbst ein")
                : page.st && page.st.style === "flach" ? qsTr("Ein ruhiger, gleitender Ton ohne Kick") : qsTr("Kick, Wusch und warmer Ton, wie im Menü eines Fußballspiels")
            NSelect {
                model: page.st ? page.st.styles : []
                current: page.st ? page.st.style : ""
                onPicked: (v) => { if (page.set(["all", "style", v])) ctl.play(["sound", "preview", "notification"]) }
            }
        }
        NRow {
            visible: !page.mixing
            title: qsTr("Tonlage")
            subtitle: qsTr("Gilt für alle Nocta-Klänge, eigene Dateien bleiben, wie sie sind")
            NSelect {
                model: page.st ? page.st.pitches : []
                current: page.st ? page.st.pitch : ""
                onPicked: (v) => { if (page.set(["all", "pitch", v])) ctl.play(["sound", "preview", "notification"]) }
            }
        }
        NRow {
            title: qsTr("Lautstärke aller Klänge")
            subtitle: page.pct(all.value)
            divider: false
            NVolumeSlider {
                id: all
                enabled: !!page.st && page.st.on
                opacity: enabled ? 1 : 0.45
                value: page.st ? page.st.volume : 1
                onPressedChanged: if (!pressed && page.st) { page.set(["all", "volume", value.toFixed(2)]); ctl.play(["sound", "preview", "notification"]) }
            }
        }
    }
    NGroup {
        visible: page.mixing
        title: qsTr("Selbst mischen")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Zum Anhören")
            subtitle: qsTr("Dieser Klang spielt nach jeder Änderung")
            Row {
                spacing: Theme.spacingSm
                NSelect {
                    model: page.st ? page.st.events.map(e => ({ value: e.id, label: e.name })) : []
                    current: page.sample
                    onPicked: (v) => { page.sample = v; ctl.play(["sound", "preview", v]) }
                }
                PlayButton { anchors.verticalCenter: parent.verticalCenter; onClicked: ctl.play(["sound", "preview", page.sample]) }
            }
        }
        Flow {
            Layout.fillWidth: true
            Layout.margins: Theme.spacingLg
            spacing: Theme.spacingSm
            Repeater {
                model: page.st ? page.st.presets : []
                delegate: TextButton {
                    required property var modelData
                    text: modelData.label
                    primary: modelData.active
                    onClicked: page.mixSet("preset", modelData.id)
                }
            }
        }
        Repeater {
            model: page.knobs
            delegate: NRow {
                id: knob
                required property int index
                required property string modelData
                readonly property var k: page.st.mix[index]
                title: k.name
                subtitle: Math.round(slider.value) + " " + k.unit + (modelData === "filter" ? qsTr(" · weiter links klingt dumpfer") : "")
                divider: index < page.knobs.length - 1
                NSlider {
                    id: slider
                    from: knob.k.min; to: knob.k.max; stepSize: knob.k.step
                    snapMode: NSlider.SnapAlways
                    value: knob.k.value
                    // Beim Loslassen (oder je Tastendruck) speichern und gleich vorspielen
                    function commit() { if (Math.round(value) !== knob.k.value) page.mixSet(knob.modelData, Math.round(value)) }
                    onPressedChanged: if (!pressed) commit()
                    onMoved: if (!pressed) commit()
                }
            }
        }
    }
    Text {
        visible: page.message !== ""
        Layout.fillWidth: true; wrapMode: Text.Wrap
        text: page.message
        color: page.failed ? Theme.colorDanger : Theme.colorAccent
        font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
    }

    Repeater {
        model: page.groups
        delegate: NGroup {
            id: grp
            required property var modelData
            title: modelData.name
            Layout.fillWidth: true
            opacity: page.st && page.st.on ? 1 : 0.5
            Behavior on opacity { NumberAnimation { duration: Theme.durationFast } }
            Repeater {
                model: grp.modelData.ids
                delegate: NRow {
                    id: row
                    required property string modelData
                    required property int index
                    readonly property var e: page.byId[modelData] || ({ name: "", on: false, volume: 1, source: "" })
                    title: e.name
                    subtitle: e.on ? page.pct(vol.value) : qsTr("Aus")
                    divider: index < grp.modelData.ids.length - 1
                    RowLayout {
                        spacing: 10
                        PlayButton { onClicked: { page.say(""); ctl.play(["sound", "preview", row.modelData]) } }
                        NSelect {
                            implicitWidth: 172
                            model: page.choices(row.modelData)
                            current: row.e.source
                            onPicked: (v) => {
                                if (v === page.pickEntry) { page.pick(row.modelData); return; }
                                if (page.set([row.modelData, "source", v])) ctl.play(["sound", "preview", row.modelData]);
                            }
                        }
                        NVolumeSlider {
                            id: vol
                            implicitWidth: 116
                            opacity: row.e.on ? 1 : 0.45
                            value: row.e.volume
                            // Beim Loslassen (oder je Tastendruck) speichern und gleich vorspielen
                            function commit() {
                                if (Math.abs(value - row.e.volume) < 0.005) return;
                                if (page.set([row.modelData, "volume", value.toFixed(2)])) ctl.play(["sound", "preview", row.modelData]);
                            }
                            onPressedChanged: if (!pressed) commit()
                            onMoved: if (!pressed) commit()
                        }
                        NSwitch { checked: row.e.on; onToggled: page.set([row.modelData, checked ? "on" : "off"]) }
                    }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Eigene Klänge")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Klang hinzufügen")
            subtitle: qsTr("MP3, WAV, M4A, MP4, AAC, OGG, Opus, FLAC, WMA, AIFF und mehr, bis 15 Sekunden")
            divider: !!page.st && page.st.own.length > 0
            TextButton { text: qsTr("Datei wählen …"); onClicked: page.pick("") }
        }
        Repeater {
            model: page.st ? page.st.own : []
            delegate: NRow {
                id: own
                required property string modelData
                required property int index
                property bool sure: false
                title: modelData
                subtitle: {
                    const used = page.st.events.filter(e => e.source === "own:" + modelData).map(e => e.name);
                    return used.length ? qsTr("Benutzt für: ") + used.join(", ") : qsTr("Noch nicht benutzt");
                }
                divider: index < page.st.own.length - 1
                Timer { running: own.sure; interval: 4000; onTriggered: own.sure = false }
                TextButton {
                    danger: own.sure
                    text: own.sure ? qsTr("Wirklich löschen?") : qsTr("Löschen")
                    onClicked: { if (!own.sure) own.sure = true; else page.take(ctl.run(["sound", "remove", own.modelData])) }
                }
            }
        }
    }
    NGroup {
        Layout.fillWidth: true
        NRow {
            title: qsTr("Alles zurücksetzen"); divider: false
            subtitle: qsTr("Nocta-Klänge und Lautstärken wie ab Werk. Eigene Klänge bleiben in der Liste.")
            TextButton { text: qsTr("Zurücksetzen"); onClicked: if (page.set(["all", "reset"])) page.say(qsTr("Alle Klänge sind wieder wie ab Werk.")) }
        }
    }
}
