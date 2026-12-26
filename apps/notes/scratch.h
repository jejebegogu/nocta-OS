// Schreibgeräusch: wird beim Schreiben gerechnet, keine Aufnahme. Tempo macht es lauter und heller,
// Druck voller und rauer; Papierkörner geben Knistern, das sich nie wiederholt.
#pragma once
#include <atomic>
#include <cmath>
#include <cstdint>

class Scratch {
public:
    // Vom Zeichnen: Tempo in mm/s, Druck 0…1; Spitze ab: speed 0
    void set(double speed, double pressure) { m_speed = float(speed); m_pressure = float(pressure); }
    void setVolume(double v) { m_volume = float(v); }
    // Klangfarbe je Stift: Füller kratzt, Gel gleitet, Textmarker quietscht dumpf
    void setPen(int pen) { m_pen = pen; }
    // Im Tonthread: n Werte mono. false = still, nichts zu hören
    bool render(float *out, int n, double rate) {
        const float speed = m_speed, pressure = m_pressure;
        static constexpr float kRough[] = {0.75f, 1.0f, 0.5f, 0.85f, 0.35f};
        static constexpr float kTone[] = {1.0f, 1.25f, 0.85f, 1.15f, 0.5f};
        const int pen = m_pen;
        const float v = std::fmin(speed / 160.f, 1.6f);
        const float level = speed < 1.5f ? 0.f : std::pow(v, 0.65f) * (0.25f + 0.95f * pressure) * m_volume * 0.42f;
        const float rough = kRough[pen] * (0.4f + 0.9f * pressure);
        bool heard = false;
        for (int i = 0; i < n; i++) {
            m_level += (level - m_level) * (level > m_level ? 0.004f : 0.0009f);
            m_v += (v - m_v) * 0.0008f;
            if (--m_wait <= 0) { // Papier ist nicht gleichmäßig: Klang wandert langsam
                m_wait = int(rate * (0.012 + 0.05 * unit()));
                m_driftTo = 0.72f + 0.6f * unit();
            }
            m_drift += (m_driftTo - m_drift) * 0.0006f;
            // Körner: je mm Weg einige, unterschiedlich hart
            const float perSample = m_v * 160.f * 3.2f / float(rate);
            if (unit() < perSample) m_grain += (unit() - 0.5f) * 5.f * rough * unit();
            m_grain *= 0.86f;
            const float noise = (unit() * 2 - 1) * 0.55f + m_grain;
            // Bandpass (SVF): Mitte 500…2600 Hz, mit dem Tempo steigend
            const float f = 2.f * std::sin(3.14159f * std::fmin((480.f + 1500.f * std::sqrt(m_v)) * m_drift * kTone[pen], 5200.f) / float(rate));
            m_low += f * m_band;
            const float high = noise - m_low - 0.85f * m_band;
            m_band += f * high;
            m_body += (noise - m_body) * 0.045f; // tiefer Anteil: Stift auf der Tischplatte
            float s = (m_band * 0.75f + m_body * (0.35f + 0.7f * pressure)) * m_level;
            m_smooth += (s - m_smooth) * 0.5f; // Höhen kappen, nichts Schrilles
            out[i] = std::tanh(m_smooth * 1.6f) * 0.6f;
            heard |= m_level > 1e-4f;
        }
        return heard;
    }

private:
    float unit() { m_seed ^= m_seed << 13; m_seed ^= m_seed >> 17; m_seed ^= m_seed << 5; return float(m_seed >> 8) / 16777216.f; }
    std::atomic<float> m_speed{0}, m_pressure{0}, m_volume{0.5f};
    std::atomic<int> m_pen{2};
    uint32_t m_seed = 0x9e3779b9;
    float m_level = 0, m_v = 0, m_drift = 1, m_driftTo = 1, m_grain = 0, m_low = 0, m_band = 0, m_body = 0, m_smooth = 0;
    int m_wait = 0;
};

// Ausgabe über PipeWire; ohne laufenden Dienst bleibt es einfach still
class ScratchOutput {
public:
    explicit ScratchOutput(Scratch *s);
    ~ScratchOutput();
    void start();        // verbindet beim ersten Mal
    void setActive(bool on);

private:
    struct Priv;
    Priv *d;
};
