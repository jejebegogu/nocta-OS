# Penumbra für Android

Gleicher Quelltext wie am Laptop. Eigen sind hier nur Stift, Ränder und Dateiauswahl
(`PenumbraActivity.java`, `../device_android.cpp`), PDF (`PdfPages.java`, `../pdf_android.cpp`) und das
Schreibgeräusch (`../scratch_android.cpp`). Warum: D-222 in `DECISIONS.md`.

## Bauen
Der Ablauf „Penumbra für Android“ (`.github/workflows/android.yml`) baut bei jeder Änderung an `apps/notes`
eine unsignierte APK für ARM und probiert die x86-Fassung mit `tests/android/probe.py` im Emulator.

## Signieren
Der Schlüssel liegt nicht im Repo, weil es öffentlich ist. Jede Fassung braucht **denselben** Schlüssel, sonst
nimmt Android sie nicht als Update an, und Deinstallieren kostet die Notizen.

    apksigner sign --ks penumbra.jks --out penumbra.apk penumbra-arm64_v8a-unsigniert.apk
