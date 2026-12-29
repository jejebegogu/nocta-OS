// Schreibgeräusch unter Android über AAudio, mit möglichst kleinem Vorlauf
#include "scratch.h"
#include <aaudio/AAudio.h>

struct ScratchOutput::Priv {
    Scratch *synth;
    AAudioStream *stream = nullptr;
    bool active = false;
    std::atomic<bool> lost{false}; // Kopfhörer gezogen o. Ä.: beim nächsten Strich neu verbinden
};

ScratchOutput::ScratchOutput(Scratch *s) : d(new Priv{s}) {}

void ScratchOutput::start() {
    if (d->lost.exchange(false) && d->stream) {
        AAudioStream_close(d->stream);
        d->stream = nullptr;
        d->active = false;
    }
    if (d->stream) return;
    AAudioStreamBuilder *b = nullptr;
    if (AAudio_createStreamBuilder(&b) != AAUDIO_OK) return;
    AAudioStreamBuilder_setFormat(b, AAUDIO_FORMAT_PCM_FLOAT);
    AAudioStreamBuilder_setChannelCount(b, 1);
    AAudioStreamBuilder_setPerformanceMode(b, AAUDIO_PERFORMANCE_MODE_LOW_LATENCY);
    AAudioStreamBuilder_setDataCallback(b, [](AAudioStream *s, void *user, void *out, int32_t frames) -> aaudio_data_callback_result_t {
        static_cast<Priv *>(user)->synth->render(static_cast<float *>(out), frames, AAudioStream_getSampleRate(s));
        return AAUDIO_CALLBACK_RESULT_CONTINUE;
    }, d);
    AAudioStreamBuilder_setErrorCallback(b, [](AAudioStream *, void *user, aaudio_result_t) { static_cast<Priv *>(user)->lost = true; }, d);
    if (AAudioStreamBuilder_openStream(b, &d->stream) != AAUDIO_OK) d->stream = nullptr;
    AAudioStreamBuilder_delete(b);
}

void ScratchOutput::setActive(bool on) {
    if (!d->stream || on == d->active) return;
    d->active = on;
    if (on) AAudioStream_requestStart(d->stream); else AAudioStream_requestPause(d->stream);
}

ScratchOutput::~ScratchOutput() {
    if (d->stream) AAudioStream_close(d->stream);
    delete d;
}
