/* RT // 93 as a library: the player of `rt93-p3` for a front end in C.
 *
 * `scripts/build-p3.sh --lib` makes target/librt93.a. One thread at a time may use a player;
 * the music and the sound card are on a thread of the player's own, which none of these calls
 * waits for but rt93_start and the two that close it.
 */
#ifndef RT93_H
#define RT93_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define RT93_TRACKS 32
#define RT93_SCOPE 1024

/* What to play through. */
enum {
    RT93_AUTO = 0,      /* the Audigy's effects, or else the processor's */
    RT93_AUDIGY_FX = 1, /* the Audigy's or nothing */
    RT93_ALSA_SW = 2,   /* the processor's, on any card */
    RT93_NULL = 3       /* no card */
};

/* What it plays through (rt93_snapshot.audio). */
enum {
    RT93_MODE_CPU_SW = 0,
    RT93_MODE_AUDIGY_FX8010 = 1,
    RT93_MODE_SILENT = 2
};

typedef struct rt93_snapshot {
    uint32_t serial;   /* one more with each, about ninety a second */
    int32_t song;      /* the song in front, or -1: then nothing is told of a song below */
    int32_t bank;      /* its bank, or -1 */
    uint32_t audio;    /* RT93_MODE_* */
    uint32_t playing;
    uint32_t paused;
    uint32_t form_pos; /* where in the song's form it is */
    uint32_t form_len;
    uint32_t section;  /* which pattern that is */
    uint32_t step;     /* and the row of it */
    uint32_t steps;
    uint32_t loops;
    uint32_t voices;
    uint32_t tracks;
    float elapsed_s;
    float cpu_load;    /* percent of its time the audio thread spends, lately */
    float cpu_peak;    /* and at worst in the last second or so */
    uint32_t xruns;    /* times the card ran dry */
    uint32_t latency;  /* frames made and not yet heard, the limiter's look-ahead with them */
    float reduction;   /* the limiter's, 0 to 1 (the processor's only) */
    float master;
    uint32_t muted;    /* a bit a track */
    uint32_t soloed;
    float vu[RT93_TRACKS];
    float flash[RT93_TRACKS]; /* 1 when a track plays a note, then falling */
    int16_t scope[RT93_SCOPE][2]; /* the last frames, a ring; the oldest is at scope_at */
    uint32_t scope_at;
} rt93_snapshot;

typedef struct rt93_player rt93_player;

/* NULL if there is no playing; `error` (may be NULL) then says why. `device` (may be NULL) is a
 * PCM for RT93_ALSA_SW, "/dev/snd/pcmC0D0p". */
rt93_player *rt93_start(int audio, const char *device, char *error, size_t error_size);
/* Fades out over a quarter of a second and puts the card's DSP back. Always call it. */
void rt93_close(rt93_player *);
/* The same (call one of them, once), and tells how it went: 0, or -1 if the sound had failed or
 * the card could not be left as it was; `error` (may be NULL) then says how. */
int rt93_close_checked(rt93_player *, char *error, size_t error_size);
/* 0 once the sound card has failed; close it then, and rt93_close_checked says why. */
int rt93_alive(const rt93_player *);

int rt93_songs(const rt93_player *);
int rt93_banks(const rt93_player *);
/* Strings are the player's, UTF-8, and good until it is closed; NULL past the end. */
const char *rt93_song_name(const rt93_player *, int song);
const char *rt93_song_mood(const rt93_player *, int song);
int rt93_song_bank(const rt93_player *, int song);
const char *rt93_track_name(const rt93_player *, int song, int track);
const char *rt93_bank_name(const rt93_player *, int bank);
/* "AUDIGY FX8010" or "CPU SW". */
const char *rt93_audio_name(const rt93_player *);

/* The newest snapshot; good until the next call of this. */
const rt93_snapshot *rt93_look(rt93_player *);

/* Each is done within a period, about 11 ms; 0 if too many wait already. */
int rt93_play(rt93_player *, int song);
int rt93_stop(rt93_player *);
int rt93_pause(rt93_player *, int paused);
int rt93_seek(rt93_player *, int form_pos, int step);
/* 0 to 1; .9 to begin with. Before the first rt93_play it is what that song begins at, so 0 there is
 * silence from its first sample; after it, a glide of some 60 ms. */
int rt93_volume(rt93_player *, float master);
int rt93_mute(rt93_player *, int track);      /* mutes, or no longer */
int rt93_solo(rt93_player *, int track);
int rt93_loop(rt93_player *, int mode); /* 0 as written, 1 the song, 2 this section, 3 once */

#ifdef __cplusplus
}
#endif
#endif
