#include "scratch.h"
#include <algorithm>
#include <pipewire/pipewire.h>
#include <spa/param/audio/format-utils.h>

struct ScratchOutput::Priv {
    Scratch *synth;
    pw_thread_loop *loop = nullptr;
    pw_stream *stream = nullptr;
    bool tried = false, active = false;
};

namespace {
constexpr int kRate = 48000;


template <class P> void process(void *data) {
    auto *d = static_cast<P *>(data);
    pw_buffer *b = pw_stream_dequeue_buffer(d->stream);
    if (!b) return;
    spa_data &out = b->buffer->datas[0];
    if (out.data) {
        uint32_t frames = out.maxsize / sizeof(float);
        if (b->requested) frames = std::min<uint32_t>(frames, uint32_t(b->requested));
        d->synth->render(static_cast<float *>(out.data), int(frames), kRate);
        out.chunk->offset = 0;
        out.chunk->stride = sizeof(float);
        out.chunk->size = frames * sizeof(float);
    }
    pw_stream_queue_buffer(d->stream, b);
}
} // namespace

ScratchOutput::ScratchOutput(Scratch *s) : d(new Priv{s}) {}

void ScratchOutput::start() {
    if (d->tried) return;
    d->tried = true;
    pw_init(nullptr, nullptr);
    d->loop = pw_thread_loop_new("nocta-notes-klang", nullptr);
    if (!d->loop) return;
    static const pw_stream_events events = [] {
        pw_stream_events e{};
        e.version = PW_VERSION_STREAM_EVENTS;
        e.process = process<Priv>;
        return e;
    }();
    // Kleine Blöcke: das Geräusch soll am Stift kleben
    pw_properties *props = pw_properties_new(PW_KEY_MEDIA_TYPE, "Audio", PW_KEY_MEDIA_CATEGORY, "Playback", PW_KEY_MEDIA_ROLE, "Game",
                                             PW_KEY_NODE_LATENCY, "256/48000", PW_KEY_APP_NAME, "Nocta Notizen", nullptr);
    d->stream = pw_stream_new_simple(pw_thread_loop_get_loop(d->loop), "nocta-notes", props, &events, d);
    uint8_t buffer[512];
    spa_pod_builder b = SPA_POD_BUILDER_INIT(buffer, sizeof(buffer));
    spa_audio_info_raw info{};
    info.format = SPA_AUDIO_FORMAT_F32;
    info.channels = 1;
    info.rate = kRate;
    info.position[0] = SPA_AUDIO_CHANNEL_MONO;
    const spa_pod *params[1] = {spa_format_audio_raw_build(&b, SPA_PARAM_EnumFormat, &info)};
    const int flags = PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS | PW_STREAM_FLAG_RT_PROCESS | PW_STREAM_FLAG_INACTIVE;
    if (d->stream && pw_stream_connect(d->stream, PW_DIRECTION_OUTPUT, PW_ID_ANY, pw_stream_flags(flags), params, 1) >= 0
        && pw_thread_loop_start(d->loop) >= 0)
        return;
    if (d->stream) pw_stream_destroy(d->stream);
    d->stream = nullptr;
    pw_thread_loop_destroy(d->loop);
    d->loop = nullptr;
}

void ScratchOutput::setActive(bool on) {
    if (!d->stream || on == d->active) return;
    d->active = on;
    pw_thread_loop_lock(d->loop);
    pw_stream_set_active(d->stream, on);
    pw_thread_loop_unlock(d->loop);
}

ScratchOutput::~ScratchOutput() {
    if (d->loop) {
        pw_thread_loop_stop(d->loop);
        if (d->stream) pw_stream_destroy(d->stream);
        pw_thread_loop_destroy(d->loop);
    }
    delete d;
}
