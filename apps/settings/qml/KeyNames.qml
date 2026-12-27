// Tastennamen der Kürzel: Anzeige und Umrechnung von Qt (Tastenkürzel und Terminal)
import QtQuick

QtObject {
    id: names
    // Anzeige eines Schritts: „ctrl+shift+s“ → ["Strg", "Umschalt", "S"]
    function chips(step) {
        const names = { "super": qsTr("Super"), "ctrl": qsTr("Strg"), "alt": qsTr("Alt"), "shift": qsTr("Umschalt"), "return": Qt.locale().name.startsWith("de") ? "Eingabe" : "Enter", "space": qsTr("Leertaste"),
                        "period": ".", "comma": ",", "minus": "-", "plus": "+", "escape": qsTr("Esc"), "backspace": qsTr("Rücktaste"), "delete": qsTr("Entf"),
                        "left": "←", "right": "→", "up": "↑", "down": "↓", "tab": qsTr("Tab"), "prior": qsTr("Bild↑"), "next": qsTr("Bild↓") };
        return step.split("+").map(p => names[p] || (p.length === 1 ? p.toUpperCase() : p.charAt(0).toUpperCase() + p.slice(1)));
    }
    // Qt-Taste → Name wie im Compositor (xkb-Keysym, klein)
    function keyName(e) {
        const k = e.key;
        if (k >= Qt.Key_A && k <= Qt.Key_Z) return String.fromCharCode(97 + k - Qt.Key_A);
        if (k >= Qt.Key_0 && k <= Qt.Key_9) return String.fromCharCode(48 + k - Qt.Key_0);
        if (k >= Qt.Key_F1 && k <= Qt.Key_F24) return "f" + (k - Qt.Key_F1 + 1);
        const m = {};
        m[Qt.Key_Space] = "space"; m[Qt.Key_Return] = "return"; m[Qt.Key_Enter] = "return"; m[Qt.Key_Tab] = "tab";
        m[Qt.Key_Backspace] = "backspace"; m[Qt.Key_Delete] = "delete"; m[Qt.Key_Insert] = "insert"; m[Qt.Key_Home] = "home";
        m[Qt.Key_End] = "end"; m[Qt.Key_PageUp] = "prior"; m[Qt.Key_PageDown] = "next"; m[Qt.Key_Left] = "left";
        m[Qt.Key_Right] = "right"; m[Qt.Key_Up] = "up"; m[Qt.Key_Down] = "down"; m[Qt.Key_Period] = "period";
        m[Qt.Key_Comma] = "comma"; m[Qt.Key_Minus] = "minus"; m[Qt.Key_Plus] = "plus"; m[Qt.Key_NumberSign] = "numbersign";
        m[Qt.Key_Print] = "print"; m[Qt.Key_Pause] = "pause";
        return m[k] || "";
    }
    function stepOf(e) {
        const name = names.keyName(e);
        if (!name) return "";
        let s = "";
        if (e.modifiers & Qt.MetaModifier) s += "super+";
        if (e.modifiers & Qt.ControlModifier) s += "ctrl+";
        if (e.modifiers & Qt.AltModifier) s += "alt+";
        if (e.modifiers & Qt.ShiftModifier) s += "shift+";
        return s + name;
    }
}
