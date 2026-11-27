/* Offline DSEE HX conversion from C.
 *   cc convert.c -Iinclude -Ldist/lib -ldseehx -Wl,-rpath,'$ORIGIN/../dist/lib'
 */
#include <stdio.h>
#include <stdlib.h>
#include "dseehx.h"

int main(int argc, char **argv) {
    if (argc < 3) {
        fprintf(stderr, "usage: %s <in> <out> [rate] [bits]\n", argv[0]);
        return 2;
    }
    int rate = argc > 3 ? atoi(argv[3]) : 0;   /* 0 = auto */
    int bits = argc > 4 ? atoi(argv[4]) : 24;
    char err[512] = {0};
    if (dseehx_convert(argv[1], argv[2], rate, bits, 1, err, sizeof err) != 0) {
        fprintf(stderr, "dseehx: %s\n", err);
        return 1;
    }
    return 0;
}
