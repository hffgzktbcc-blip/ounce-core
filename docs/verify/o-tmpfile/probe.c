// O_TMPFILE probe: one plain line per check, run on the real chip and on each ounce-core engine.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static void line(const char *name, long r) {
    if (r < 0) printf("%s: error %d\n", name, errno);
    else printf("%s: ok %ld\n", name, r);
}

int main(void) {
    errno = 0;
    int fd = open("/tmp", O_TMPFILE | O_RDWR, 0600);
    line("open /tmp O_TMPFILE|O_RDWR gives a descriptor (1 = yes)", fd >= 0 ? 1 : -1);
    if (fd >= 0) {
        line("write 10 bytes", write(fd, "TMPFILE_OK", 10));
        line("lseek back to 0", lseek(fd, 0, SEEK_SET));
        char buf[16] = {0};
        long n = read(fd, buf, 10);
        line("read 10 bytes back", n);
        printf("read back text: %s\n", buf);
        struct stat st;
        errno = 0;
        int r = fstat(fd, &st);
        line("fstat", r);
        if (r == 0) printf("fstat links %ld, size %ld, regular file %d\n", (long)st.st_nlink, (long)st.st_size, S_ISREG(st.st_mode) ? 1 : 0);
        close(fd);
    }
    errno = 0;
    int fd2 = open("/tmp", O_TMPFILE | O_RDONLY, 0600);
    line("open /tmp O_TMPFILE|O_RDONLY (chip refuses)", fd2);
    errno = 0;
    int fd3 = open("/tmp/probe_regular", O_RDWR | O_CREAT, 0600);
    if (fd3 >= 0) {
        close(fd3);
        errno = 0;
        line("O_TMPFILE on a regular file (chip refuses)", open("/tmp/probe_regular", O_TMPFILE | O_RDWR, 0600));
        unlink("/tmp/probe_regular");
    }
    errno = 0;
    line("O_TMPFILE on a missing path (chip refuses)", open("/tmp/probe_missing_dir", O_TMPFILE | O_RDWR, 0600));
    return 0;
}
