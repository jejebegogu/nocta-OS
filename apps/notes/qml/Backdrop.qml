// Eigener Grund, wo kein Compositor Glas hinter das Fenster legt: Nocta-Nacht mit zwei Lichtern
import QtQuick
import Nocta.Design

Rectangle {
    id: b
    clip: true
    gradient: Gradient { GradientStop { position: 0; color: Qt.darker(Theme.colorBackground, 1.12) } GradientStop { position: 1; color: Theme.colorSurfaceSunken } }
    component Glow: Canvas {
        property color tone
        property real strength: 0.3
        onToneChanged: requestPaint()
        onPaint: {
            const c = getContext("2d"), r = width / 2, g = c.createRadialGradient(r, r, 0, r, r, r)
            c.reset()
            for (let i = 0; i <= 8; i++) g.addColorStop(i / 8, Qt.alpha(tone, strength * Math.pow(1 - i / 8, 2)))
            c.fillStyle = g; c.fillRect(0, 0, width, height)
        }
    }
    Glow { width: 640; height: 640; x: -260; y: -340; tone: Theme.colorGlowLagoon }
    Glow { width: 560; height: 560; x: b.width - 260; y: b.height - 240; tone: Theme.colorGlowLagoon; strength: 0.16 }
}
