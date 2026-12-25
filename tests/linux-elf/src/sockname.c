/* getsockname and getpeername on a socketpair, and what they refuse. bash asks getpeername about its stdin when it
 * starts. Every line is what Linux and qemu-aarch64 8.2.2 print with stdin from /dev/null. */
#include "common.h"

#define SYS_close 57
#define SYS_socketpair 199
#define SYS_getsockname 204
#define SYS_getpeername 205
#define AF_UNIX 1
#define SOCK_STREAM 1
#define SOCK_DGRAM 2

static unsigned char addr[16];
static unsigned int len;

static void line(const char *name, i64 v) {
    put(name);
    put("=");
    if (v < 0) {
        put("-");
    }
    putdec(v < 0 ? (u64)-v : (u64)v);
    put("\n");
}

/* Call nr on fd with room for `room` bytes; print the result, the length written back and the bytes changed. */
static void ask(const char *name, u64 nr, int fd, unsigned int room) {
    for (u64 i = 0; i < sizeof addr; i++) {
        addr[i] = 0xaa;
    }
    len = room;
    line(name, sys3(nr, fd, addr, &len));
    line("  len", (i64)len);
    line("  byte0", addr[0]);
    line("  byte1", addr[1]);
    line("  byte2", addr[2]);
}

void _start(void) {
    int sv[2];
    ask("peer of stdin", SYS_getpeername, 0, 16);
    ask("name of stdin", SYS_getsockname, 0, 16);
    ask("peer of a closed descriptor", SYS_getpeername, 99, 16);

    for (int type = SOCK_STREAM; type <= SOCK_DGRAM; type++) {
        line("socketpair", sys6(SYS_socketpair, AF_UNIX, (u64)type, 0, (u64)sv, 0, 0));
        ask("name", SYS_getsockname, sv[0], 16);
        ask("peer", SYS_getpeername, sv[0], 16);
        ask("room for 1", SYS_getpeername, sv[1], 1);
        ask("room for 0", SYS_getpeername, sv[1], 0);
        ask("negative room", SYS_getpeername, sv[1], 0xffffffffu);
        len = 16;
        line("bad address", sys3(SYS_getpeername, sv[0], 8, &len));
        line("bad length pointer", sys3(SYS_getpeername, sv[0], addr, 8));
        len = 0;
        line("bad address, no room", sys3(SYS_getpeername, sv[0], 8, &len));
        sys3(SYS_close, sv[1], 0, 0);
        ask("peer after the other end closed", SYS_getpeername, sv[0], 16);
        sys3(SYS_close, sv[0], 0, 0);
    }
    quit(0);
}
