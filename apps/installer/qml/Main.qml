// Installationsassistent: Willkommen → Region → Festplatte → Konto → Überblick → Installation.
// Alle Eingaben bleiben bis „Jetzt installieren“ im Fenster; erst dann geht der Plan (mit
// Passwort) über stdin an nocta-install. Vorher prüft nocta-install check den Plan.
import QtQuick
import QtQuick.Window
import QtQuick.Layouts
import Nocta.Design

Window {
    id: win
    width: 1000; height: 680
    minimumWidth: 860; minimumHeight: 600
    visible: true
    title: qsTr("Nocta installieren")
    color: "transparent"

    readonly property var titles: [qsTr("Willkommen"), qsTr("Region"), qsTr("Festplatte"), qsTr("Konto"), qsTr("Überblick"), qsTr("Installation")]
    property int page: 0

    // Plan
    property string language: Qt.locale().name.startsWith("de") ? "de_DE.UTF-8" : "en_US.UTF-8"
    property string keyboard: "de"
    readonly property var keyboards: installer.keyboards()
    property string timezone: "Europe/Berlin"
    property string disk: ""
    // Dual Boot: nur diese Partition ersetzen ("" = ganze Platte)
    property string partition: ""
    // Festplatte verschlüsseln (LUKS, D-222); kann nur ein Abbild, das alles dafür mitbringt
    property bool encrypt: false
    readonly property string cryptErr: {
        const p = cryptF.text
        if (p === "") return ""
        if (!/^[\x20-\x7e]*$/.test(p)) return qsTr("Keine Umlaute oder Sonderzeichen wie €: Beim Start ließen sie sich vielleicht nicht eintippen.")
        if (p.length < 8) return qsTr("Mindestens 8 Zeichen.")
        return ""
    }
    readonly property string crypt2Err: crypt2F.text !== "" && crypt2F.text !== cryptF.text ? qsTr("Die Passwörter stimmen nicht überein.") : ""
    readonly property bool cryptOk: !encrypt || (cryptF.text !== "" && cryptErr === "" && crypt2F.text === cryptF.text)
    readonly property string keyboardName: (keyboards.find(k => k.value === keyboard) || { label: keyboard }).label
    property bool userEdited: false
    property bool hostEdited: false
    property bool confirmed: false
    property bool checkOk: false
    property bool checking: false
    property var checkMessages: []
    property bool closeBlocked: false

    readonly property var selectedDisk: installer.disks.find(d => d.path === win.disk) || null
    readonly property var selectedPart: selectedDisk && partition !== "" ? (selectedDisk.partitions || []).find(p => p.path === partition) || null : null
    // Freier, nicht zugeordneter Platz ("free:START")
    readonly property var selectedFree: selectedDisk && partition !== "" ? (selectedDisk.free || []).find(f => f.id === partition) || null : null
    // Liegt Windows auf der Platte, ist „ganze Platte“ nur nach ausdrücklicher Wahl möglich
    readonly property bool hasWindows: !!selectedDisk && (selectedDisk.partitions || []).some(p => p.fstype === "ntfs" || p.fstype === "BitLocker")
    property bool wholeDisk: false
    function partName(p) { return (p.label || p.fstype || p.path.replace("/dev/", "")) + (p.label && p.fstype ? " (" + p.fstype + ")" : "") }
    function partWhy(p) {
        if (p.esp) return qsTr("EFI-Systempartition, bleibt unverändert")
        if (p.fstype === "ntfs" || p.fstype === "BitLocker") return qsTr("Windows, bleibt unverändert")
        if (p.mounted) return qsTr("Gerade eingehängt")
        if (!p.replaceable) return p.size < 17 * 1073741824 ? qsTr("Zu klein (mindestens 17 GiB)") : qsTr("Systempartition, bleibt unverändert")
        return qsTr("Wird gelöscht. Nocta kommt hierher, alles andere bleibt.")
    }
    readonly property var reserved: ["root", "daemon", "bin", "sys", "sync", "games", "man", "lp", "mail", "news", "uucp",
        "proxy", "www-data", "backup", "list", "irc", "nobody", "messagebus", "polkitd", "_greetd", "admin", "sudo"]

    function plan() {
        const p = {
            disk: win.disk, partition: win.partition, hostname: hostF.text, timezone: win.timezone, language: win.language, keyboard: win.keyboard,
            user: { name: userF.text, fullname: nameF.text.trim(), password: pwF.text, autologin: autoSw.checked }
        }
        if (win.encrypt) p.encryption = { password: cryptF.text }
        return p
    }
    // Wie DiskCard: unter 10 GB eine Nachkommastelle, damit 0,2-GB- und 0,5-GB-Partitionen nicht als 0 bzw. 1 GB erscheinen
    function size(b) {
        const gb = b / 1e9
        return gb >= 1000 ? (gb / 1000).toLocaleString(Qt.locale(), "f", 1) + qsTr(" TB")
             : gb >= 10 ? Math.round(gb) + qsTr(" GB") : gb.toLocaleString(Qt.locale(), "f", 1) + qsTr(" GB")
    }
    // „Jürgen Groß“ → „juergen“
    function slug(s) {
        return s.toLowerCase().replace(/ä/g, "ae").replace(/ö/g, "oe").replace(/ü/g, "ue").replace(/ß/g, "ss")
                .normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9_-]/g, "")
    }
    readonly property string userErr: {
        const u = userF.text
        if (u === "") return ""
        if (!/^[a-z_][a-z0-9_-]{0,31}$/.test(u)) return qsTr("Nur Kleinbuchstaben, Ziffern, - und _, beginnend mit einem Buchstaben, höchstens 32 Zeichen.")
        if (reserved.indexOf(u) >= 0) return qsTr("Dieser Name ist für das System reserviert.")
        return ""
    }
    readonly property string hostErr: hostF.text !== "" && !/^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(hostF.text)
        ? qsTr("Nur Kleinbuchstaben, Ziffern und Bindestrich, höchstens 63 Zeichen.") : ""
    readonly property string pwErr: pw2F.text !== "" && pw2F.text !== pwF.text ? qsTr("Die Passwörter stimmen nicht überein.") : ""
    readonly property bool accountOk: userF.text !== "" && userErr === "" && hostF.text !== "" && hostErr === ""
        && pwF.text !== "" && pw2F.text === pwF.text

    readonly property bool canNext: page === 0 || page === 1 || (page === 2 && !!selectedDisk && !selectedDisk.system && (partition !== "" ? (!!selectedPart && selectedPart.replaceable) || !!selectedFree : (wholeDisk || !hasWindows))) || (page === 3 && accountOk && cryptOk)

    function go(p) {
        page = p
        if (p === 4) { confirmed = false; checkOk = false; checking = true; checkMessages = []; installer.check(plan()) }
    }
    Connections {
        target: installer
        // Die Löschwarnung steht schon im roten Kasten darunter
        function onChecked(ok, messages) { win.checking = false; win.checkOk = ok; win.checkMessages = ok ? messages.filter(m => m.indexOf(qsTr("gelöscht")) < 0) : messages }
    }
    onClosing: (close) => { if (installer.running) { close.accepted = false; win.closeBlocked = true; blockTimer.restart() } }
    Timer { id: blockTimer; interval: 4000; onTriggered: win.closeBlocked = false }

    RowLayout {
        anchors.fill: parent
        spacing: 0
        // Seitenleiste
        Item {
            Layout.preferredWidth: 248; Layout.fillHeight: true
            Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.colorEdgeLightSoft }
            Column {
                x: Theme.spacingXl; y: Theme.spacingXl; width: parent.width - 2 * Theme.spacingXl
                spacing: Theme.spacingXxl
                Column {
                    spacing: 2
                    Text { text: "Nocta"; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
                    Text { text: qsTr("Installation"); color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                }
                Steps { width: parent.width; titles: win.titles; current: win.page === 5 && installer.done ? 6 : win.page }
            }
        }

        // Inhalt
        ColumnLayout {
            Layout.fillWidth: true; Layout.fillHeight: true
            spacing: 0
            Item {
                id: pages
                Layout.fillWidth: true; Layout.fillHeight: true
                clip: true

                // ---------- 0 Willkommen ----------
                Page {
                    index: 0
                    Column {
                        width: parent.width; spacing: Theme.spacingXl
                        y: Math.max(0, (pages.height - height) / 2 - 2 * Theme.spacingXxl)
                        Rectangle { // Leuchtpunkt als Zeichen
                            width: 72; height: 72; radius: 36
                            gradient: Gradient {
                                GradientStop { position: 0; color: Theme.colorGlowLagoon }
                                GradientStop { position: 1; color: Theme.colorGlowCoral }
                            }
                            Rectangle { anchors.centerIn: parent; width: 30; height: 30; radius: 15; color: Theme.colorTextPrimary; opacity: 0.9 }
                            SequentialAnimation on scale {
                                loops: Animation.Infinite; running: Theme.motionFactor > 0
                                NumberAnimation { to: 1.05; duration: 1800 * Theme.motionFactor; easing.type: Easing.InOutSine }
                                NumberAnimation { to: 1.0; duration: 1800 * Theme.motionFactor; easing.type: Easing.InOutSine }
                            }
                        }
                        Text { text: qsTr("Willkommen bei Nocta"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeDisplay; font.weight: Font.DemiBold }
                        Text {
                            width: Math.min(parent.width, 560); wrapMode: Text.Wrap; lineHeight: 1.3
                            text: qsTr("In wenigen Schritten richtest du Nocta auf diesem Rechner ein: Sprache und Zeitzone wählen, eine Festplatte aussuchen, ein Konto anlegen. Bis du auf „Jetzt installieren“ klickst, wird nichts verändert.")
                            color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg
                        }
                        Row {
                            spacing: Theme.spacingLg
                            Repeater {
                                model: [{ g: "drive", t: qsTr("Btrfs mit Schnappschüssen") }, { g: "lock", t: qsTr("Konto mit Passwort") }, { g: "globe", t: qsTr("Deutsch oder Englisch") }]
                                delegate: Rectangle {
                                    required property var modelData
                                    width: chip.implicitWidth + 2 * Theme.spacingMd; height: 34; radius: Theme.radiusFull
                                    color: Qt.rgba(1, 1, 1, 0.06); border.width: 1; border.color: Theme.colorEdgeLightSoft
                                    Row {
                                        id: chip; anchors.centerIn: parent; spacing: Theme.spacingSm
                                        NGlyph { name: modelData.g; width: 16; height: 16; color: Theme.colorAccent; anchors.verticalCenter: parent.verticalCenter }
                                        Text { text: modelData.t; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; anchors.verticalCenter: parent.verticalCenter }
                                    }
                                }
                            }
                        }
                    }
                }

                // ---------- 1 Region ----------
                Page {
                    index: 1
                    title: qsTr("Sprache und Region")
                    subtitle: qsTr("Gilt für das installierte System. Du kannst alles später in den Einstellungen ändern.")
                    Column {
                        width: parent.width; spacing: Theme.spacingLg
                        Row {
                            width: parent.width; spacing: Theme.spacingLg
                            Repeater {
                                model: [{ v: "de_DE.UTF-8", t: "Deutsch", s: "Deutschland" }, { v: "en_US.UTF-8", t: "English", s: "United States" }]
                                delegate: Rectangle {
                                    required property var modelData
                                    readonly property bool sel: win.language === modelData.v
                                    width: (parent.width - Theme.spacingLg) / 2; height: 84; radius: Theme.radiusLg
                                    color: sel ? Qt.rgba(0.16, 0.62, 0.56, 0.16) : lm.containsMouse ? Qt.rgba(1, 1, 1, 0.07) : Qt.rgba(0, 0, 0, 0.14)
                                    border.width: sel ? 2 : 1; border.color: sel ? Theme.colorAccent : Theme.colorEdgeLightSoft
                                    Behavior on color { ColorAnimation { duration: Theme.durationHover } }
                                    Column {
                                        anchors.verticalCenter: parent.verticalCenter; x: Theme.spacingLg; spacing: 2
                                        Text { text: modelData.t; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
                                        Text { text: modelData.s; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
                                    }
                                    Rectangle {
                                        anchors.right: parent.right; anchors.rightMargin: Theme.spacingLg; anchors.verticalCenter: parent.verticalCenter
                                        width: 22; height: 22; radius: 11; color: sel ? Theme.colorAccent : "transparent"
                                        border.width: sel ? 0 : 1; border.color: Theme.colorEdgeLightSoft
                                        NGlyph { anchors.centerIn: parent; name: "check"; width: 14; height: 14; color: Theme.colorTextOnAccent; visible: parent.parent.sel }
                                    }
                                    MouseArea { id: lm; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { win.language = modelData.v; installer.setLanguage(modelData.v) } }
                                }
                            }
                        }
                        NGroup {
                            width: parent.width
                            NRow {
                                title: qsTr("Tastaturbelegung")
                                NSelect { implicitWidth: 300; model: win.keyboards; current: win.keyboard; onPicked: (v) => { win.keyboard = v; installer.setKeyboard(v) } }
                            }
                            NRow {
                                title: qsTr("Zeitzone"); divider: false
                                subtitle: new Date().toLocaleTimeString(Qt.locale(), "HH:mm") + qsTr(" Uhr laut diesem Rechner")
                                NSelect { implicitWidth: 300; model: installer.timezones(); current: win.timezone; onPicked: (v) => win.timezone = v }
                            }
                        }
                    }
                }

                // ---------- 2 Festplatte ----------
                Page {
                    index: 2
                    title: qsTr("Wohin soll Nocta?")
                    subtitle: qsTr("Wähle die Festplatte und dann, ob Nocta die ganze Platte oder nur eine Partition bekommt. Neben Windows: eine Partition ersetzen.")
                    Column {
                        width: parent.width; spacing: Theme.spacingMd
                        Text {
                            visible: installer.diskError !== ""
                            width: parent.width; wrapMode: Text.Wrap
                            text: installer.diskError
                            color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                        Repeater {
                            model: installer.disks
                            delegate: DiskCard {
                                required property var modelData
                                width: parent.width
                                disk: modelData
                                selected: win.disk === modelData.path
                                onPicked: { if (win.disk !== modelData.path) { win.disk = modelData.path; win.partition = ""; win.wholeDisk = false } }
                            }
                        }
                        // Was ersetzen? Ganze Platte oder eine Partition (Dual Boot)
                        Text {
                            visible: !!win.selectedDisk && (win.selectedDisk.partitions || []).length > 0
                            text: qsTr("Wohin genau?")
                            color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold
                        }
                        NGroup {
                            visible: !!win.selectedDisk && (win.selectedDisk.partitions || []).length > 0
                            width: parent.width
                            Repeater {
                                model: win.selectedDisk ? win.selectedDisk.free || [] : []
                                delegate: PartChoice {
                                    required property var modelData
                                    title: qsTr("Freier Platz · ") + win.size(modelData.size)
                                    subtitle: qsTr("Nichts wird gelöscht. Nocta kommt in den freien Platz, alles andere bleibt.")
                                    selected: win.partition === modelData.id
                                    onPicked: { win.partition = modelData.id; win.wholeDisk = false }
                                }
                            }
                            Repeater {
                                model: win.selectedDisk ? win.selectedDisk.partitions || [] : []
                                delegate: PartChoice {
                                    required property var modelData
                                    title: qsTr("Nur ") + win.partName(modelData) + " · " + win.size(modelData.size) + " (" + modelData.path + ")"
                                    subtitle: win.partWhy(modelData)
                                    locked: !modelData.replaceable
                                    selected: win.partition === modelData.path
                                    onPicked: { win.partition = modelData.path; win.wholeDisk = false }
                                }
                            }
                            PartChoice {
                                title: qsTr("Die ganze Festplatte")
                                subtitle: win.hasWindows ? qsTr("Löscht auch Windows und alle Daten darauf!") : qsTr("Alle Partitionen werden gelöscht.")
                                selected: win.partition === "" && (win.wholeDisk || !win.hasWindows)
                                divider: false
                                onPicked: { win.partition = ""; win.wholeDisk = true }
                            }
                        }
                        Btn { kind: "ghost"; text: qsTr("Neu einlesen"); onClicked: installer.refreshDisks() }
                    }
                }

                // ---------- 3 Konto ----------
                Page {
                    index: 3
                    title: qsTr("Dein Konto")
                    subtitle: qsTr("Mit diesem Konto meldest du dich an. Es darf das System verwalten (sudo).")
                    GridLayout {
                        width: parent.width
                        columns: 2; columnSpacing: Theme.spacingXl; rowSpacing: Theme.spacingLg
                        Field {
                            id: nameF; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop; label: qsTr("Dein Name"); placeholder: qsTr("z. B. Lina Berg")
                            input.onTextEdited: if (!win.userEdited) userF.text = win.slug(text.split(" ")[0] || "")
                        }
                        Field {
                            id: userF; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop; label: qsTr("Benutzername"); hint: qsTr("Für die Anmeldung und den persönlichen Ordner.")
                            error: win.userErr
                            input.onTextEdited: win.userEdited = true
                        }
                        Field {
                            id: pwF; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop; label: qsTr("Passwort"); password: true
                            hint: text !== "" && text.length < 8 ? qsTr("Kurz. Mindestens 8 Zeichen sind sicherer.") : ""
                        }
                        Field { id: pw2F; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop; label: qsTr("Passwort wiederholen"); password: true; error: win.pwErr }
                        Field {
                            id: hostF; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop; label: qsTr("Gerätename"); hint: qsTr("So heißt der Rechner im Netzwerk.")
                            text: "nocta"; error: win.hostErr
                        }
                        Item { Layout.fillWidth: true }
                        // Verschlüsselung (LUKS): gilt für das, was Nocta bekommt, nie für Windows
                        NGroup {
                            visible: installer.canEncrypt
                            Layout.columnSpan: 2; Layout.fillWidth: true
                            NRow {
                                title: qsTr("Festplatte verschlüsseln"); divider: win.encrypt
                                subtitle: qsTr("Ohne Passwort liest niemand deine Daten, auch nicht mit ausgebauter Festplatte. Empfohlen für Laptops. Windows daneben bleibt, wie es ist.")
                                NSwitch { checked: win.encrypt; onToggled: win.encrypt = checked }
                            }
                            Item {
                                visible: win.encrypt
                                width: parent.width; implicitHeight: cryptCol.implicitHeight + 2 * Theme.spacingLg
                                Column {
                                    id: cryptCol
                                    x: Theme.spacingLg; y: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg; spacing: Theme.spacingMd
                                    RowLayout {
                                        width: parent.width; spacing: Theme.spacingXl
                                        Field {
                                            id: cryptF; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop
                                            label: qsTr("Festplatten-Passwort"); password: true; error: win.cryptErr
                                        }
                                        Field {
                                            id: crypt2F; Layout.fillWidth: true; Layout.preferredWidth: 1; Layout.alignment: Qt.AlignTop
                                            label: qsTr("Passwort wiederholen"); password: true; error: win.crypt2Err
                                        }
                                    }
                                    Text {
                                        width: parent.width; wrapMode: Text.Wrap
                                        text: qsTr("Du gibst es bei jedem Einschalten ein, auf einer Tastatur mit der Belegung „%1“. Vergisst du es, sind die Daten weg. Niemand kann es zurücksetzen.").arg(win.keyboardName)
                                        color: Theme.colorWarning; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption + 1
                                    }
                                }
                            }
                        }
                        NGroup {
                            Layout.columnSpan: 2; Layout.fillWidth: true
                            NRow {
                                title: qsTr("Automatisch anmelden"); divider: false
                                subtitle: win.encrypt ? qsTr("Beim Einschalten fragt Nocta dann nur nach dem Festplatten-Passwort.")
                                    : qsTr("Startet ohne Passwortabfrage. Nur sinnvoll, wenn niemand sonst an den Rechner kommt.")
                                NSwitch { id: autoSw }
                            }
                        }
                    }
                }

                // ---------- 4 Überblick ----------
                Page {
                    index: 4
                    title: qsTr("Alles bereit")
                    subtitle: qsTr("Prüfe die Angaben. Danach geht es los.")
                    Column {
                        width: parent.width; spacing: Theme.spacingLg
                        NGroup {
                            width: parent.width
                            Repeater {
                                model: [
                                    [qsTr("Festplatte"), win.selectedDisk ? (win.selectedDisk.model || win.disk) + " · " + win.size(win.selectedDisk.size) + " (" + win.disk + ")" : "–"],
                                    [qsTr("Ziel"), win.selectedFree ? qsTr("Freier Platz (") + win.size(win.selectedFree.size) + qsTr("), nichts wird gelöscht")
                                        : win.selectedPart ? win.partName(win.selectedPart) + " (" + win.partition + qsTr("), Rest bleibt") : qsTr("Die ganze Festplatte")],
                                    [qsTr("Verschlüsselung"), win.encrypt ? qsTr("An, mit Festplatten-Passwort") : qsTr("Aus")],
                                    [qsTr("Konto"), nameF.text.trim() !== "" ? nameF.text.trim() + " (" + userF.text + ")" : userF.text],
                                    [qsTr("Anmeldung"), autoSw.checked ? qsTr("Automatisch") : qsTr("Mit Passwort")],
                                    [qsTr("Gerätename"), hostF.text],
                                    [qsTr("Sprache"), win.language === "de_DE.UTF-8" ? "Deutsch" : "English"],
                                    [qsTr("Tastatur"), win.keyboardName],
                                    [qsTr("Zeitzone"), win.timezone.replace(/_/g, " ")]
                                ]
                                delegate: NRow {
                                    required property var modelData
                                    required property int index
                                    title: modelData[0]; divider: index < 8
                                    Text { text: modelData[1]; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; elide: Text.ElideMiddle; width: Math.min(implicitWidth, 420) }
                                }
                            }
                        }
                        // Prüfergebnis des Backends
                        Text {
                            visible: win.checking || win.checkMessages.length > 0
                            width: parent.width; wrapMode: Text.Wrap
                            text: win.checking ? qsTr("Plan wird geprüft …") : win.checkMessages.join("\n")
                            color: win.checking ? Theme.colorTextTertiary : win.checkOk ? Theme.colorWarning : Theme.colorDanger
                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                        // Löschwarnung mit Bestätigung
                        Rectangle {
                            width: parent.width; radius: Theme.radiusLg
                            height: warn.implicitHeight + 2 * Theme.spacingLg
                            color: Qt.rgba(0.9, 0.3, 0.3, 0.10); border.width: 1; border.color: Qt.rgba(0.9, 0.3, 0.3, 0.45)
                            RowLayout {
                                id: warn
                                x: Theme.spacingLg; y: Theme.spacingLg; width: parent.width - 2 * Theme.spacingLg
                                spacing: Theme.spacingLg
                                Column {
                                    Layout.fillWidth: true; spacing: 2
                                    Text { text: win.selectedFree ? qsTr("Nocta kommt in den freien Platz") : qsTr("Alle Daten auf ") + (win.partition || win.disk) + qsTr(" werden gelöscht"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg; font.weight: Font.DemiBold }
                                    Text {
                                        width: parent.width; wrapMode: Text.Wrap
                                        readonly property var parts: win.selectedDisk ? win.selectedDisk.partitions || [] : []
                                        readonly property var others: parts.filter(p => p.path !== win.partition)
                                        text: win.selectedFree
                                            ? qsTr("Unverändert bleiben: ") + (parts.map(p => win.partName(p)).join(", ") || "–") + qsTr(". Im Startmenü kannst du danach zwischen Nocta und Windows wählen.")
                                            : win.selectedPart
                                            ? qsTr("Darauf liegt jetzt: ") + win.partName(win.selectedPart) + qsTr(". Unverändert bleiben: ") + (others.map(p => win.partName(p)).join(", ") || "–")
                                              + qsTr(". Im Startmenü kannst du danach zwischen Nocta und Windows wählen. Das Löschen lässt sich nicht rückgängig machen.")
                                            : parts.length === 0 ? qsTr("Die Festplatte enthält keine Partitionen.")
                                            : qsTr("Darauf liegt jetzt: ") + parts.map(p => win.partName(p)).join(", ") + qsTr(". Das lässt sich nicht rückgängig machen.")
                                        color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                                    }
                                }
                                NSwitch { id: confirmSw; checked: win.confirmed; onToggled: win.confirmed = checked }
                            }
                        }
                    }
                }

                // ---------- 5 Installation ----------
                Page {
                    index: 5
                    title: installer.done ? "" : installer.error !== "" ? qsTr("Installation fehlgeschlagen") : qsTr("Nocta wird installiert")
                    subtitle: installer.done || installer.error !== "" ? "" : qsTr("Das dauert ein paar Minuten. Lass den Rechner eingeschaltet.")
                    Column {
                        width: parent.width; spacing: Theme.spacingXl
                        visible: !installer.done
                        Row {
                            spacing: Theme.spacingSm
                            Text { id: pctT; text: installer.percent; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: 56; font.weight: Font.Light }
                            Text { text: "%"; color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeTitle; anchors.baseline: pctT.baseline }
                        }
                        Rectangle { // Fortschrittsbalken mit wanderndem Glanz
                            width: parent.width; height: 10; radius: 5; color: Theme.colorSurfaceSunken; clip: true
                            Rectangle {
                                id: fill
                                height: parent.height; radius: 5
                                width: parent.width * installer.percent / 100
                                color: installer.error !== "" ? Theme.colorDanger : Theme.colorAccent
                                Behavior on width { NumberAnimation { duration: Theme.durationSlow; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeStandard } }
                                Rectangle {
                                    width: 80; height: parent.height
                                    visible: installer.running
                                    gradient: Gradient {
                                        orientation: Gradient.Horizontal
                                        GradientStop { position: 0; color: "transparent" }
                                        GradientStop { position: 0.5; color: Theme.colorSheen }
                                        GradientStop { position: 1; color: "transparent" }
                                    }
                                    NumberAnimation on x { from: -80; to: fill.width; duration: 1600 * Theme.motionFactor; loops: Animation.Infinite; running: installer.running && Theme.motionFactor > 0 }
                                }
                            }
                        }
                        Column {
                            spacing: Theme.spacingMd
                            Repeater {
                                model: [["partition", qsTr("Festplatte einteilen")], ["format", qsTr("Dateisysteme anlegen")], ["copy", qsTr("System kopieren")], ["configure", qsTr("Konto, Sprache und Zeitzone einrichten")], ["bootloader", qsTr("Startmenü einrichten")]]
                                delegate: Row {
                                    id: ph
                                    required property var modelData
                                    required property int index
                                    readonly property var order: ["start", "partition", "format", "copy", "configure", "bootloader", "done"]
                                    readonly property int cur: order.indexOf(installer.step)
                                    readonly property bool isDone: cur > index + 1
                                    readonly property bool isActive: cur === index + 1
                                    spacing: Theme.spacingMd
                                    Rectangle {
                                        width: 20; height: 20; radius: 10; anchors.verticalCenter: parent.verticalCenter
                                        color: ph.isDone ? Theme.colorAccent : "transparent"
                                        border.width: ph.isDone ? 0 : 2
                                        border.color: ph.isActive ? (installer.error !== "" ? Theme.colorDanger : Theme.colorAccent) : Theme.colorEdgeLightSoft
                                        NGlyph { anchors.centerIn: parent; name: "check"; width: 14; height: 14; color: Theme.colorTextOnAccent; visible: ph.isDone }
                                        SequentialAnimation on opacity {
                                            running: ph.isActive && installer.running && Theme.motionFactor > 0; loops: Animation.Infinite
                                            onStopped: parent.opacity = 1
                                            NumberAnimation { to: 0.35; duration: 700 * Theme.motionFactor; easing.type: Easing.InOutSine }
                                            NumberAnimation { to: 1; duration: 700 * Theme.motionFactor; easing.type: Easing.InOutSine }
                                        }
                                    }
                                    Column {
                                        anchors.verticalCenter: parent.verticalCenter
                                        Text {
                                            text: ph.modelData[1]
                                            color: ph.isActive ? Theme.colorTextPrimary : ph.isDone ? Theme.colorTextSecondary : Theme.colorTextTertiary
                                            font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody; font.weight: ph.isActive ? Font.DemiBold : Font.Normal
                                        }
                                        Text {
                                            visible: ph.isActive && installer.message !== "" && installer.message !== ph.modelData[1]
                                            text: installer.message
                                            color: Theme.colorTextTertiary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeCaption
                                        }
                                    }
                                }
                            }
                        }
                        Text {
                            visible: installer.error !== ""
                            width: parent.width; wrapMode: Text.Wrap
                            text: installer.error
                            color: Theme.colorDanger; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                        Text {
                            visible: win.closeBlocked
                            text: qsTr("Das Fenster lässt sich während der Installation nicht schließen.")
                            color: Theme.colorWarning; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody
                        }
                    }
                    // Fertig
                    Column {
                        visible: installer.done
                        width: parent.width; spacing: Theme.spacingXl
                        y: Math.max(0, (pages.height - height) / 2 - 2 * Theme.spacingXxl)
                        Rectangle {
                            width: 84; height: 84; radius: 42; color: Theme.colorAccent
                            scale: installer.done ? 1 : 0.3
                            Behavior on scale { NumberAnimation { duration: Theme.durationOpen; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeSpring } }
                            NGlyph { anchors.centerIn: parent; name: "check"; width: 44; height: 44; color: Theme.colorTextOnAccent }
                        }
                        Text { text: qsTr("Nocta ist installiert"); color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeDisplay; font.weight: Font.DemiBold }
                        Text {
                            width: Math.min(parent.width, 540); wrapMode: Text.Wrap; lineHeight: 1.3
                            text: qsTr("Starte den Rechner neu und zieh dabei den Installationsstick ab. Danach meldest du dich als ") + userF.text + qsTr(" an.")
                            color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBodyLg
                        }
                    }
                }
            }

            // Fußleiste
            Item {
                Layout.fillWidth: true; Layout.preferredHeight: 68
                Rectangle { width: parent.width; height: 1; color: Theme.colorEdgeLightSoft }
                Btn {
                    anchors.left: parent.left; anchors.leftMargin: Theme.spacingXxl; anchors.verticalCenter: parent.verticalCenter
                    kind: "ghost"
                    visible: (win.page > 0 && win.page < 5) || (win.page === 5 && installer.error !== "" && !installer.running)
                    text: win.page === 5 ? qsTr("Zurück zum Überblick") : qsTr("Zurück")
                    onClicked: win.go(win.page === 5 ? 4 : win.page - 1)
                }
                Row {
                    anchors.right: parent.right; anchors.rightMargin: Theme.spacingXxl; anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.spacingMd
                    Btn {
                        visible: win.page < 4
                        text: win.page === 0 ? qsTr("Los geht’s") : qsTr("Weiter")
                        enabled: win.canNext
                        onClicked: win.go(win.page + 1)
                    }
                    Btn {
                        visible: win.page === 4
                        kind: "danger"; text: qsTr("Jetzt installieren")
                        enabled: win.confirmed && win.checkOk && !win.checking
                        onClicked: { win.go(5); installer.run(win.plan()) }
                    }
                    Btn {
                        visible: win.page === 5 && installer.done
                        text: qsTr("Neu starten")
                        onClicked: installer.reboot()
                    }
                }
            }
        }
    }

    // Seite mit Titel; gleitet beim Wechsel seitlich ein und blendet über
    component Page: Item {
        id: pg
        property int index
        property string title
        property string subtitle
        default property alias content: body.data
        readonly property bool shown: win.page === index
        width: pages.width; height: pages.height
        x: shown ? 0 : (index < win.page ? -40 : 40)
        opacity: shown ? 1 : 0
        visible: opacity > 0
        Behavior on x { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeDecelerate } }
        Behavior on opacity { NumberAnimation { duration: Theme.durationNormal; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.easeStandard } }
        Column {
            id: head
            x: Theme.spacingXxl; y: Theme.spacingXxl; width: parent.width - 2 * Theme.spacingXxl
            spacing: Theme.spacingXs
            visible: pg.title !== ""
            Text { text: pg.title; color: Theme.colorTextPrimary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeHeadline; font.weight: Font.DemiBold }
            Text { width: parent.width; wrapMode: Text.Wrap; text: pg.subtitle; visible: text !== ""; color: Theme.colorTextSecondary; font.family: Theme.fontFamily; font.pixelSize: Theme.fontSizeBody }
        }
        Flickable {
            x: Theme.spacingXxl; width: parent.width - 2 * Theme.spacingXxl
            y: pg.title !== "" ? head.y + head.height + Theme.spacingXl : Theme.spacingXxl
            height: parent.height - y - Theme.spacingLg
            contentHeight: body.height; clip: true
            boundsBehavior: Flickable.StopAtBounds
            Item { id: body; width: parent.width; height: childrenRect.height }
        }
    }
}
