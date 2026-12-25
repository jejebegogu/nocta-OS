// Ton (D-048): Ausgabegerät, Gesamtlautstärke bis 150 %, Lautstärke pro App (Mixer), Mikrofon.
// Daten aus `nocta-ctl audio` (PipeWire); WirePlumber merkt sich die App-Lautstärken selbst.
import QtQuick
import QtQuick.Layouts
import Nocta.Design

ColumnLayout {
    id: page
    property bool active: false
    property var audio: null
    spacing: 16
    // Neu lesen, solange die Seite offen ist (neue Apps tauchen auf), aber nie während gezogen wird
    property bool dragging: false
    function refresh() {
        if (dragging) return;
        const r = ctl.run(["audio"]);
        audio = (r && r.sinks !== undefined) ? r : null;
    }
    onActiveChanged: if (active) refresh()
    Timer { interval: 1500; repeat: true; running: page.active; onTriggered: page.refresh() }
    function pct(v) { return Math.round(v * 100) + " %" }
    function defaultOf(list) { for (const d of (list || [])) if (d.default) return d; return null }
    readonly property var sink: defaultOf(audio ? audio.sinks : [])
    readonly property var source: defaultOf(audio ? audio.sources : [])
    function setVolume(id, v) { ctl.run(["set", "node_volume", String(id), v.toFixed(2)]) }
    function toggleMute(id) { ctl.run(["set", "node_mute", String(id), "toggle"]); refresh() }

    NGroup {
        title: qsTr("Ausgabe")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Ausgabegerät")
            subtitle: !page.audio ? qsTr("PipeWire nicht gefunden") : (page.audio.sinks.length === 0 ? qsTr("Kein Ausgabegerät erkannt") : "")
            NSelect {
                enabled: !!page.audio && page.audio.sinks.length > 1
                model: page.audio ? page.audio.sinks.map(d => ({ value: String(d.id), label: d.label })) : []
                current: page.sink ? String(page.sink.id) : ""
                onPicked: (v) => { ctl.run(["set", "default", v]); page.refresh() }
            }
        }
        NRow {
            title: qsTr("Lautstärke")
            subtitle: !page.sink || !page.sink.volume ? "–" : (page.sink.volume.muted ? qsTr("Stumm") : page.pct(page.sink.volume.level) + (page.sink.volume.level > 1.0 ? qsTr(" · verstärkt") : ""))
            divider: false
            RowLayout {
                spacing: 10
                NGlyph {
                    width: 18; height: 18
                    name: "sound"
                    color: page.sink && page.sink.volume && page.sink.volume.muted ? Theme.colorTextTertiary : Theme.colorTextSecondary
                    scale: muteArea.pressed ? 0.86 : 1
                    Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                    MouseArea { id: muteArea; anchors.fill: parent; anchors.margins: -6; enabled: !!page.sink; onClicked: page.toggleMute(page.sink.id) }
                }
                NVolumeSlider {
                    id: master
                    enabled: !!page.sink && !!page.sink.volume
                    value: page.sink && page.sink.volume ? page.sink.volume.level : 0
                    onPressedChanged: page.dragging = pressed
                    onMoved: masterSet.restart()
                    Timer { id: masterSet; interval: 60; onTriggered: if (page.sink) page.setVolume(page.sink.id, master.value) }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Apps")
        Layout.fillWidth: true
        NRow {
            visible: !page.audio || page.audio.streams.length === 0
            title: qsTr("Gerade spielt keine App Ton ab")
            subtitle: qsTr("Sobald eine App Ton ausgibt, steht sie hier mit eigenem Regler.")
            divider: false
        }
        Repeater {
            model: page.audio ? page.audio.streams : []
            delegate: NRow {
                required property var modelData
                required property int index
                title: modelData.label
                icon: modelData.icon || ""
                subtitle: !modelData.volume ? "" : (modelData.volume.muted ? qsTr("Stumm") : page.pct(modelData.volume.level))
                divider: index < page.audio.streams.length - 1
                RowLayout {
                    spacing: 10
                    NGlyph {
                        width: 16; height: 16
                        name: "sound"
                        color: modelData.volume && modelData.volume.muted ? Theme.colorTextTertiary : Theme.colorTextSecondary
                        scale: appMute.pressed ? 0.86 : 1
                        Behavior on scale { NumberAnimation { duration: Theme.durationPress; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                        MouseArea { id: appMute; anchors.fill: parent; anchors.margins: -6; onClicked: page.toggleMute(modelData.id) }
                    }
                    NVolumeSlider {
                        id: appVol
                        value: modelData.volume ? modelData.volume.level : 1
                        // stumm: Regler gedämpft wie im Kontrollzentrum, bleibt aber bedienbar
                        opacity: modelData.volume && modelData.volume.muted ? 0.45 : 1
                        Behavior on opacity { NumberAnimation { duration: Theme.durationFast } }
                        onPressedChanged: page.dragging = pressed
                        onMoved: appSet.restart()
                        Timer { id: appSet; interval: 60; onTriggered: page.setVolume(modelData.id, appVol.value) }
                    }
                }
            }
        }
    }

    NGroup {
        title: qsTr("Eingabe")
        Layout.fillWidth: true
        NRow {
            title: qsTr("Mikrofon")
            subtitle: !page.audio ? qsTr("PipeWire nicht gefunden") : (page.audio.sources.length === 0 ? qsTr("Kein Mikrofon erkannt") : "")
            NSelect {
                enabled: !!page.audio && page.audio.sources.length > 1
                model: page.audio ? page.audio.sources.map(d => ({ value: String(d.id), label: d.label })) : []
                current: page.source ? String(page.source.id) : ""
                onPicked: (v) => { ctl.run(["set", "default", v]); page.refresh() }
            }
        }
        NRow {
            title: qsTr("Eingangspegel")
            subtitle: !page.source || !page.source.volume ? "–" : (page.source.volume.muted ? qsTr("Stumm") : page.pct(page.source.volume.level))
            divider: false
            NVolumeSlider {
                id: mic
                to: 1.0
                enabled: !!page.source && !!page.source.volume
                value: page.source && page.source.volume ? page.source.volume.level : 0
                onPressedChanged: page.dragging = pressed
                onMoved: micSet.restart()
                Timer { id: micSet; interval: 60; onTriggered: if (page.source) page.setVolume(page.source.id, mic.value) }
            }
        }
    }
}
