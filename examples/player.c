/* include/rt93.h at work: plays the song named, or lists them.
 *
 *   scripts/build-p3.sh --lib
 *   i686-buildroot-linux-musl-gcc -march=pentium3 -O2 -static -Iinclude examples/player.c \
 *       target/librt93.a -o target/player
 */
#include <rt93.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

int main(int argc, char **argv) {
    char error[256];
    int audio = argc > 2 ? atoi(argv[2]) : RT93_AUTO;
    rt93_player *p = rt93_start(argc > 1 ? audio : RT93_NULL, NULL, error, sizeof error);
    int i, song = -1;
    if (!p) {
        fprintf(stderr, "%s\n", error);
        return 1;
    }
    for (i = 0; i < rt93_songs(p); i++) {
        if (argc < 2)
            printf("%-24s %s\n", rt93_bank_name(p, rt93_song_bank(p, i)), rt93_song_name(p, i));
        else if (!strcmp(argv[1], rt93_song_name(p, i)))
            song = i;
    }
    if (argc > 1 && rt93_play(p, song)) {
        printf("%s, %s\n", rt93_audio_name(p), rt93_song_mood(p, song));
        for (i = 0; i < 50 && rt93_alive(p); i++) {
            struct timespec tenth = {0, 100000000};
            const rt93_snapshot *s = rt93_look(p);
            uint32_t t, k;
            int top = 0;
            for (k = 0; k < RT93_SCOPE; k++)
                if (abs(s->scope[k][0]) > top) top = abs(s->scope[k][0]);
            printf("\r%5.1f s  row %2u/%u  cpu %4.1f%%  top %5d ", s->elapsed_s, s->step + 1,
                   s->steps, s->cpu_load, top);
            for (t = 0; t < s->tracks; t++)
                printf(" %s%c", rt93_track_name(p, song, t), s->vu[t] > 0.05f ? '#' : '.');
            fflush(stdout);
            nanosleep(&tenth, NULL);
        }
        puts("");
    }
    if (rt93_close_checked(p, error, sizeof error)) {
        fprintf(stderr, "%s\n", error);
        return 1;
    }
    return 0;
}
