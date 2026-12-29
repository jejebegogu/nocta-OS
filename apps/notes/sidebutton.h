// Eine Stifttaste für zwei Aufgaben (S Pen): angetippt ist sie die obere Taste vom Laptop (Waffenrad),
// gehalten oder mit ihr aufgesetzt die untere (Radierer).
#pragma once
#include <cstdint>

struct SideButton {
    static constexpr int kTapMs = 180; // wie kEraserHoldMs in input.cpp: ab da bleibt der Radierer
    bool down = false, used = false;
    int64_t since = 0;

    // Meldet den Stand der Taste. true = war nur angetippt
    bool update(bool now, bool contact, int64_t ms) {
        if (now && !down) { since = ms; used = contact; }
        if (now && contact) used = true;
        const bool tap = !now && down && !used && ms - since < kTapMs;
        down = now;
        return tap;
    }
};
