/* Random bytes after fork: a parent and two children each draw from getrandom and /dev/urandom. On Linux all
 * processes draw from the kernel's one generator, so none of the six draws repeats another. */
#include "common.h"

#define SYS_openat 56
#define SYS_close 57
#define SYS_pipe2 59
#define SYS_read 63
#define SYS_clone 220
#define SYS_wait4 260
#define SYS_getrandom 278
#define SIGCHLD 17

static u64 from_getrandom(void) {
    u64 v = 0;
    sys3(SYS_getrandom, &v, sizeof v, 0);
    return v;
}

static u64 from_urandom(void) {
    u64 v = 0;
    i64 fd = sys6(SYS_openat, (u64)-100, (u64) "/dev/urandom", 0, 0, 0, 0);
    sys3(SYS_read, fd, &v, sizeof v);
    sys3(SYS_close, fd, 0, 0);
    return v;
}

void _start(void) {
    int fds[2];
    u64 got[6] = {0, 0, 0, 0, 0, 0};
    sys3(SYS_pipe2, fds, 0, 0);
    for (int child = 0; child < 2; child++) {
        if (sys6(SYS_clone, SIGCHLD, 0, 0, 0, 0, 0) == 0) {
            u64 mine[2];
            mine[0] = from_getrandom();
            mine[1] = from_urandom();
            sys3(SYS_write, fds[1], mine, sizeof mine);
            quit(0);
        }
        sys6(SYS_wait4, (u64)-1, 0, 0, 0, 0, 0);
        sys3(SYS_read, fds[0], &got[2 * child], 2 * sizeof got[0]);
    }
    got[4] = from_getrandom();
    got[5] = from_urandom();

    u64 repeated = 0, empty = 0;
    for (int i = 0; i < 6; i++) {
        if (!got[i]) empty++;
        for (int j = i + 1; j < 6; j++)
            if (got[i] == got[j]) repeated++;
    }
    put("draws=6 repeated=");
    putdec(repeated);
    put(" empty=");
    putdec(empty);
    put("\n");
    quit(0);
}
