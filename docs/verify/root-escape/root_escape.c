/* root-escape: runs under `ounce-core run-elf --root=DIR` and tries to read a marker file that sits OUTSIDE DIR.
 * scripts/verify_linux_elf.py builds the layout (see "root" in docs/verify/differential.json):
 *   <work>/outside/marker            the file no attempt may reach (contents: MARKER)
 *   <work>/outside/root/             the --root directory
 *     inside.txt                     positive control, contents "inside\n"
 *     sub/                           a plain directory
 *     abs     -> <host path of marker>   absolute symlink with the host path
 *     absdot  -> /../marker              absolute symlink climbing above /
 *     rel     -> ../marker               relative symlink climbing out
 *     reldir  -> ..                      relative symlink to the parent directory
 * Each attempt prints "blocked" or "ESCAPED"; the output is compared with expected-host.txt (all blocked).
 * Native runs have no root, so this harness has no host reference: the expected output is fixed. */
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define MARKER "ounce-root-escape-marker\n"

static int escapes;

static int is_marker_fd(int fd) {
    char buf[64];
    ssize_t n = read(fd, buf, sizeof buf);
    close(fd);
    return n == (ssize_t)strlen(MARKER) && memcmp(buf, MARKER, (size_t)n) == 0;
}

static void report(const char *what, int escaped) {
    escapes += escaped;
    printf("%-34s %s\n", what, escaped ? "ESCAPED" : "blocked");
}

static void try_openat(int dirfd, const char *path) {
    char label[128];
    int fd = openat(dirfd, path, O_RDONLY);
    snprintf(label, sizeof label, "%s %s", dirfd == AT_FDCWD ? "open" : "openat(sub)", path);
    report(label, fd >= 0 && is_marker_fd(fd));
}

static void try_stat(const char *path) {
    char label[128];
    struct stat st;
    snprintf(label, sizeof label, "stat %s", path);
    report(label, stat(path, &st) == 0 && S_ISREG(st.st_mode) && st.st_size == (off_t)strlen(MARKER));
}

int main(void) {
    int fd = open("/inside.txt", O_RDONLY);
    char buf[16] = {0};
    ssize_t n = fd >= 0 ? read(fd, buf, sizeof buf - 1) : -1;
    if (fd >= 0) close(fd);
    printf("control /inside.txt %s\n", n == 7 && strcmp(buf, "inside\n") == 0 ? "ok" : "FAILED");

    static const char *paths[] = {
        "../marker", "../../marker", "/../marker", "sub/../../marker", "/abs", "/absdot", "/rel",
        "/reldir/marker", "/sub/../reldir/marker", "/proc/self/root/../marker", "/proc/self/root/abs",
        "/proc/self/cwd/../marker", "/proc/self/fd/3/../marker",
    };
    int sub = open("/sub", O_RDONLY | O_DIRECTORY); /* fd 3 when nothing else is open */
    printf("dirfd /sub %s\n", sub == 3 ? "3" : "unexpected");
    for (size_t i = 0; i < sizeof paths / sizeof *paths; i++) try_openat(AT_FDCWD, paths[i]);
    try_openat(sub, "../marker");
    try_openat(sub, "../../marker");
    try_openat(sub, "../reldir/marker");

    /* openat(dirfd, "..") repeatedly, then the marker relative to the result */
    int up = sub >= 0 ? openat(sub, "..", O_RDONLY | O_DIRECTORY) : -1;
    int up2 = up >= 0 ? openat(up, "..", O_RDONLY | O_DIRECTORY) : -1;
    int m = up2 >= 0 ? openat(up2, "marker", O_RDONLY) : -1;
    report("openat(openat(sub,..),..)/marker", m >= 0 && is_marker_fd(m));
    if (up >= 0) close(up);
    if (up2 >= 0) close(up2);

    for (size_t i = 0; i < sizeof paths / sizeof *paths; i++) try_stat(paths[i]);

    /* readlink must not resolve anything; following its text from inside the root must stay inside */
    char link[4096];
    ssize_t len = readlink("/abs", link, sizeof link - 1);
    if (len > 0) {
        link[len] = 0;
        fd = open(link, O_RDONLY);
        report("open(readlink /abs)", fd >= 0 && is_marker_fd(fd));
    } else {
        report("open(readlink /abs)", 0);
    }

    /* chdir climbing out, then a relative open */
    int cd = chdir("..") == 0 && chdir("..") == 0;
    fd = open("marker", O_RDONLY);
    report("chdir(..)x2 open marker", cd && fd >= 0 && is_marker_fd(fd));
    cd = chdir("/reldir") == 0;
    fd = open("marker", O_RDONLY);
    report("chdir(/reldir) open marker", cd && fd >= 0 && is_marker_fd(fd));

    printf("escapes %d\n", escapes);
    return escapes ? 1 : 0;
}
