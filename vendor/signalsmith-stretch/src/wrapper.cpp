#include "signalsmith-stretch.h"
#include <cstddef>

typedef signalsmith::stretch::SignalsmithStretch<float> Stretch;

// One channel of interleaved audio.
template <typename T>
struct Interleaved {
    T *data;
    int channels;
    struct Channel {
        T *data;
        int stride;
        T &operator[](size_t i) const { return data[i * stride]; }
    };
    Channel operator[](size_t c) const { return Channel{data + c, channels}; }
};

extern "C" {
Stretch *rustify_stretch_new(int channels, float rate) {
    auto *s = new Stretch(1);
    s->presetDefault(channels, rate);
    return s;
}
void rustify_stretch_free(Stretch *s) { delete s; }
int rustify_stretch_input_latency(const Stretch *s) { return int(s->inputLatency()); }
int rustify_stretch_output_latency(const Stretch *s) { return int(s->outputLatency()); }
void rustify_stretch_pitch(Stretch *s, float semitones, float tonality, int voice) {
    s->setTransposeSemitones(semitones, tonality);
    s->setFormantSemitones(0, voice != 0);
}
void rustify_stretch_process(Stretch *s, int channels, const float *in, int n, float *out, int m) {
    s->process(Interleaved<const float>{in, channels}, n, Interleaved<float>{out, channels}, m);
}
}
