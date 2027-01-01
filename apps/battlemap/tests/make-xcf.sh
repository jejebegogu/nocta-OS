#!/usr/bin/env bash
# Erzeugt die GIMP-Testdateien mit echtem GIMP (2.10):  tests/make-xcf.sh
cd "$(dirname "$0")"
layer() { # Bild Name B H x y R G B Sichtbar
    echo "(let* ((l (car (gimp-layer-new img $2 $3 RGBA-IMAGE \"$1\" 100 LAYER-MODE-NORMAL)))) (gimp-image-insert-layer img l ${10:-0} 0) (gimp-layer-set-offsets l $4 $5) (gimp-drawable-fill l FILL-TRANSPARENT) (gimp-image-select-ellipse img CHANNEL-OP-REPLACE (+ $4 2) (+ $5 2) (- $2 4) (- $3 4)) (gimp-context-set-foreground '($6 $7 $8)) (gimp-edit-fill l FILL-FOREGROUND) (gimp-selection-none img) (gimp-item-set-visible l $9))"
}
body() {
    echo "(gimp-context-set-antialias FALSE)(let* ((img (car (gimp-image-new 600 400 RGB))) (bg (car (gimp-layer-new img 600 400 RGB-IMAGE \"Floor\" 100 LAYER-MODE-NORMAL))) (g (car (gimp-layer-group-new img))) (many (car (gimp-layer-new img 600 400 RGBA-IMAGE \"Many\" 100 LAYER-MODE-NORMAL))))
      (gimp-image-insert-layer img bg 0 0) (gimp-context-set-foreground '(40 120 60)) (gimp-drawable-fill bg FILL-FOREGROUND)
      (gimp-image-grid-set-spacing img 50 50)
      (gimp-image-insert-layer img many 0 0) (gimp-drawable-fill many FILL-TRANSPARENT)
      (gimp-context-set-foreground '(200 30 30))
      (for-each (lambda (x) (gimp-image-select-ellipse img CHANNEL-OP-REPLACE (+ 2 (* x 100)) 302 46 46) (gimp-edit-fill many FILL-FOREGROUND)) '(0 1 2 3 4 5)) (gimp-selection-none img)
      (gimp-image-insert-layer img g 0 0) (gimp-item-set-name g \"Enemies\")
      $(layer Goblin 50 50 100 50 10 200 30 TRUE g) $(layer Dragon 150 150 300 100 220 120 20 TRUE g)
      $(layer Hero 50 50 200 200 30 60 230 TRUE) $(layer Ambush 50 50 0 0 250 250 0 FALSE)
      $1 )"
}
save() { echo "(gimp-xcf-save 0 img bg \"$1\" \"$1\")"; }
run() { gimp-console -i -n -d -f -b "$1" -b '(gimp-quit 0)' >/dev/null 2>&1; }
run "$(body "$(save rle.xcf)")"
run "$(body "(gimp-image-convert-precision img PRECISION-FLOAT-LINEAR) $(save float.xcf)")"
run "$(body "(gimp-image-convert-precision img PRECISION-U16-GAMMA) $(save u16.xcf)")"
# Mit Farbpalette kennt GIMP keine Gruppen
run "$(body "(gimp-image-reorder-item img (car (gimp-image-get-layer-by-name img \"Goblin\")) 0 0) (gimp-image-reorder-item img (car (gimp-image-get-layer-by-name img \"Dragon\")) 0 0) (gimp-image-remove-layer img g) (gimp-image-convert-indexed img CONVERT-DITHER-NONE CONVERT-PALETTE-GENERATE 32 FALSE FALSE \"\") $(save indexed.xcf)")"
ls -l ./*.xcf
