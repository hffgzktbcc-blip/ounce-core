// Probe for /proc/self/stat: one printed line per check, the same text on the real chip and in ounce-core.
// Only things that do not change between runs are printed (no pid, no times).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

int main(int argc, char **argv) {
    struct stat st;
    errno = 0; int r1 = stat("/proc/self/stat", &st); int e1 = r1 < 0 ? errno : 0;
    errno = 0; int r2 = access("/proc/self/stat", R_OK); int e2 = r2 < 0 ? errno : 0;
    printf("stat=%d:%d access=%d:%d\n", r1, e1, r2, e2);
    printf("regular file: %s, mode %o, size %ld\n", S_ISREG(st.st_mode) ? "yes" : "no", st.st_mode & 0777, (long)st.st_size);
    errno = 0; int w = open("/proc/self/stat", O_WRONLY); printf("open for writing: %d:%d\n", w < 0 ? -1 : 0, w < 0 ? errno : 0);
    if (w >= 0) { errno = 0; ssize_t k = write(w, "x", 1); printf("write of 1 byte: %ld:%d\n", (long)k, k < 0 ? errno : 0); close(w); }
    int fd = open("/proc/self/stat", O_RDONLY);
    printf("open for reading: %s\n", fd >= 0 ? "yes" : "no");
    char buf[4096]; ssize_t n = fd >= 0 ? read(fd, buf, sizeof buf - 1) : -1;
    printf("read gives a line: %s\n", n > 0 && buf[n - 1] == '\n' ? "yes" : "no");
    if (n <= 0) return 1;
    buf[n] = 0;
    // name between the first '(' and the LAST ')'
    char *lp = strchr(buf, '('); char *rp = strrchr(buf, ')');
    char comm[64] = ""; if (lp && rp && rp > lp && rp - lp < 64) { memcpy(comm, lp + 1, rp - lp - 1); comm[rp - lp - 1] = 0; }
    const char *base = strrchr(argv[0], '/'); base = base ? base + 1 : argv[0];
    printf("name in line is the program's file name (cut to 15): %s\n", strncmp(comm, base, 15) == 0 && strlen(comm) == (strlen(base) < 15 ? strlen(base) : 15) ? "yes" : "no");
    int fields = 2; for (char *p = rp + 2; *p && *p != '\n'; p++) if (*p == ' ') fields++;
    printf("field count: %d\n", fields + 1);
    printf("state letter: %c\n", rp[2] == 'R' || rp[2] == 'S' ? 'R' : rp[2]);
    printf("pid field is a number: %s\n", buf[0] >= '0' && buf[0] <= '9' ? "yes" : "no");
    return 0;
}
