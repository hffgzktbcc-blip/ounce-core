/* Guest coverage for the Linux syscalls that no other fixture calls.
 * Each check prints "<name>: ok" or "<name>: WRONG". The runner test executes this ELF with
 * --deterministic (so the clocks are the fixed virtual clock) and expects every line to be ok,
 * then status 134 from the final tgkill(SIGABRT). Pass argv "root" with --root pointing at a
 * directory that contains a file "motd" and a symlink "link" whose text is "inside".
 *
 * A few calls have no failure return in this emulator: getpid/getppid/getuid/geteuid/getgid/
 * getegid, getgroups, sched_yield, set_tid_address and umask. For socket (of a family with no
 * sockets here), sendfile and clone3 the failure is the result checked. */
#include "common.h"

typedef unsigned int u32;
typedef unsigned char u8;

#define AT_FDCWD (-100)
#define EPERM 1
#define ENOENT 2
#define ESRCH 3
#define EBADF 9
#define ENOMEM 12
#define EFAULT 14
#define EACCES 13
#define ENOTDIR 20
#define EINVAL 22
#define ENOTTY 25
#define ESPIPE 29
#define EROFS 30
#define ERANGE 34
#define ENOSYS 38
#define ENODATA 61
#define EOPNOTSUPP 95
#define EAFNOSUPPORT 97

#define O_RDONLY 0
#define O_WRONLY 1
#define O_RDWR 2
#define O_CREAT 0100
#define O_TRUNC 01000
#define O_APPEND 02000
#define O_DIRECTORY 040000
#define O_CLOEXEC 02000000

#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define F_GETFD 1
#define F_SETFL 4
#define F_GETFL 3
#define F_DUPFD 0

#define SYS_getcwd 17
#define SYS_openat 56
#define SYS_close 57
#define SYS_read 63
#define SYS_dup 23
#define SYS_dup3 24
#define SYS_fcntl 25
#define SYS_ioctl 29
#define SYS_unlinkat 35
#define SYS_statfs 43
#define SYS_fstatfs 44
#define SYS_ftruncate 46
#define SYS_faccessat 48
#define SYS_chdir 49
#define SYS_fchdir 50
#define SYS_getdents64 61
#define SYS_lseek 62
#define SYS_readv 65
#define SYS_pread64 67
#define SYS_pwrite64 68
#define SYS_sendfile 71
#define SYS_ppoll 73
#define SYS_readlinkat 78
#define SYS_newfstatat 79
#define SYS_fstat 80
#define SYS_set_tid_address 96
#define SYS_nanosleep 101
#define SYS_clock_gettime 113
#define SYS_clock_nanosleep 115
#define SYS_sched_setaffinity 122
#define SYS_sched_getaffinity 123
#define SYS_sched_yield 124
#define SYS_tkill 130
#define SYS_tgkill 131
#define SYS_rt_sigprocmask 135
#define SYS_setgid 144
#define SYS_setuid 146
#define SYS_setresuid 147
#define SYS_setresgid 149
#define SYS_getgroups 158
#define SYS_uname 160
#define SYS_getrlimit 163
#define SYS_setrlimit 164
#define SYS_umask 166
#define SYS_prctl 167
#define SYS_getcpu 168
#define SYS_gettimeofday 169
#define SYS_getpid 172
#define SYS_getppid 173
#define SYS_getuid 174
#define SYS_geteuid 175
#define SYS_getgid 176
#define SYS_getegid 177
#define SYS_mremap 216
#define SYS_madvise 233
#define SYS_prlimit64 261
#define SYS_getrandom 278
#define SYS_clone3 435
#define SYS_faccessat2 439
#define SYS_socket 198

#define PR_SET_NAME 15
#define PR_GET_NAME 16
#define SIG_SETMASK 2
#define TIMER_ABSTIME 1
#define CLOCK_MONOTONIC 1
#define CLOCK_PROCESS_CPUTIME_ID 2
#define RLIMIT_STACK 3
#define RLIMIT_NOFILE 7
#define RLIMIT_AS 9
#define RLIMIT_RTTIME 15
#define STACK_SIZE (8 * 1024 * 1024)
#define MREMAP_MAYMOVE 1
#define MADV_DONTNEED 4
#define PROT_RW 3
#define MAP_PRIVATE_ANON 0x22
#define POLLIN 0x001
#define POLLOUT 0x004

static int failed;

static void check(const char *name, int ok) {
    put(name);
    put(ok ? ": ok\n" : ": WRONG\n");
    if (!ok) failed = 1;
}

static void check_eq(const char *name, i64 got, i64 want) {
    if (got == want) {
        check(name, 1);
        return;
    }
    put(name);
    put(": WRONG got ");
    if (got < 0) {
        put("-");
        putdec((u64)(-got));
    } else {
        putdec((u64)got);
    }
    put("\n");
    failed = 1;
}

static int streq(const char *a, const char *b) {
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}

static u64 rd64(const u8 *p) {
    u64 v = 0;
    for (int i = 0; i < 8; i++) v |= (u64)p[i] << (8 * i);
    return v;
}

static u32 rd32(const u8 *p) {
    return (u32)p[0] | ((u32)p[1] << 8) | ((u32)p[2] << 16) | ((u32)p[3] << 24);
}

static i64 open_at(const char *path, u64 flags, u64 mode) {
    return sys6(SYS_openat, (u64)AT_FDCWD, (u64)path, flags, mode, 0, 0);
}

static i64 x6(u64 nr, u64 a, u64 b, u64 c, u64 d) { return sys6(nr, a, b, c, d, 0, 0); }

static void time_checks(void) {
    struct { u64 sec, nsec; } ts;
    check_eq("gettimeofday null", sys6(SYS_gettimeofday, 0, 0, 0, 0, 0, 0), 0);
    check_eq("gettimeofday EFAULT", sys6(SYS_gettimeofday, 1, 0, 0, 0, 0, 0), -EFAULT);
    check("gettimeofday", sys6(SYS_gettimeofday, (u64)&ts, 0, 0, 0, 0, 0) == 0 && ts.sec == 1700000000 && ts.nsec == 0);

    ts.sec = 0;
    ts.nsec = 0;
    check_eq("nanosleep zero", sys6(SYS_nanosleep, (u64)&ts, 0, 0, 0, 0, 0), 0);
    check_eq("clock_gettime", sys3(SYS_clock_gettime, CLOCK_MONOTONIC, &ts, 0), 0);
    u64 before = ts.sec * 1000000000UL + ts.nsec;
    ts.sec = 1;
    ts.nsec = 500000000;
    check_eq("nanosleep", sys6(SYS_nanosleep, (u64)&ts, 0, 0, 0, 0, 0), 0);
    check_eq("clock_gettime after", sys3(SYS_clock_gettime, CLOCK_MONOTONIC, &ts, 0), 0);
    u64 after = ts.sec * 1000000000UL + ts.nsec;
    check("nanosleep advances", after - before >= 1500000000UL);
    ts.nsec = 1000000000;
    check_eq("nanosleep EINVAL", sys6(SYS_nanosleep, (u64)&ts, 0, 0, 0, 0, 0), -EINVAL);

    ts.sec = 0;
    ts.nsec = 0;
    check_eq("clock_nanosleep", sys6(SYS_clock_nanosleep, CLOCK_MONOTONIC, TIMER_ABSTIME, (u64)&ts, 0, 0, 0), 0);
    check_eq("clock_nanosleep EINVAL", sys6(SYS_clock_nanosleep, CLOCK_PROCESS_CPUTIME_ID, 0, (u64)&ts, 0, 0, 0), -EINVAL);
}

static void random_and_uname(void) {
    /* First 16 bytes of the fixed-seed xorshift used by getrandom. */
    static const u8 want[16] = {34, 190, 124, 6, 114, 85, 23, 122, 148, 138, 75, 213, 122, 250, 69, 187};
    u8 buf[256];
    int i, match = 1;
    check_eq("getrandom", sys6(SYS_getrandom, (u64)buf, 16, 0, 0, 0, 0), 16);
    for (i = 0; i < 16; i++) if (buf[i] != want[i]) match = 0;
    check("getrandom bytes", match);
    check_eq("getrandom EINVAL", sys6(SYS_getrandom, (u64)buf, 8, 8, 0, 0, 0), -EINVAL);
    check_eq("getrandom EFAULT", sys6(SYS_getrandom, 1, 8, 0, 0, 0, 0), -EFAULT);

    u8 u[65 * 6];
    for (i = 0; i < (int)sizeof u; i++) u[i] = 0xff;
    check_eq("uname", sys6(SYS_uname, (u64)u, 0, 0, 0, 0, 0), 0);
    check("uname fields",
          streq((char *)u, "Linux") && streq((char *)u + 65, "ounce-core") &&
              streq((char *)u + 130, "6.1.0-ounce-core") && streq((char *)u + 195, "#1 SMP") &&
              streq((char *)u + 260, "aarch64") && streq((char *)u + 325, "(none)"));
    check_eq("uname EFAULT", sys6(SYS_uname, 1, 0, 0, 0, 0, 0), -EFAULT);
}

static void ids_and_scheduler(void) {
    check_eq("umask", sys6(SYS_umask, 0, 0, 0, 0, 0, 0), 022);
    check_eq("umask restore", sys6(SYS_umask, 022, 0, 0, 0, 0, 0), 0);

    check_eq("getpid", sys6(SYS_getpid, 0, 0, 0, 0, 0, 0), 1);
    check_eq("getppid", sys6(SYS_getppid, 0, 0, 0, 0, 0, 0), 0);
    check_eq("getuid", sys6(SYS_getuid, 0, 0, 0, 0, 0, 0), 1000);
    check_eq("geteuid", sys6(SYS_geteuid, 0, 0, 0, 0, 0, 0), 1000);
    check_eq("getgid", sys6(SYS_getgid, 0, 0, 0, 0, 0, 0), 1000);
    check_eq("getegid", sys6(SYS_getegid, 0, 0, 0, 0, 0, 0), 1000);
    check_eq("setuid", sys6(SYS_setuid, 1000, 0, 0, 0, 0, 0), 0);
    check_eq("setuid EPERM", sys6(SYS_setuid, 0, 0, 0, 0, 0, 0), -EPERM);
    check_eq("setgid", sys6(SYS_setgid, 1000, 0, 0, 0, 0, 0), 0);
    check_eq("setgid EPERM", sys6(SYS_setgid, 0, 0, 0, 0, 0, 0), -EPERM);
    check_eq("setresuid", sys6(SYS_setresuid, (u64)-1, 1000, (u64)-1, 0, 0, 0), 0);
    check_eq("setresuid EPERM", sys6(SYS_setresuid, 0, 1000, 1000, 0, 0, 0), -EPERM);
    check_eq("setresgid", sys6(SYS_setresgid, (u64)-1, 1000, (u64)-1, 0, 0, 0), 0);
    check_eq("setresgid EPERM", sys6(SYS_setresgid, 0, 1000, 1000, 0, 0, 0), -EPERM);
    check_eq("getgroups", sys6(SYS_getgroups, 0, 0, 0, 0, 0, 0), 0);
    check_eq("sched_yield", sys6(SYS_sched_yield, 0, 0, 0, 0, 0, 0), 0);
    check_eq("set_tid_address", sys6(SYS_set_tid_address, 0, 0, 0, 0, 0, 0), 1);

    u8 name[16];
    for (int i = 0; i < 16; i++) name[i] = 0xff;
    check("prctl",
          sys6(SYS_prctl, PR_SET_NAME, (u64)"guest", 0, 0, 0, 0) == 0 &&
              sys6(SYS_prctl, PR_GET_NAME, (u64)name, 0, 0, 0, 0) == 0 && streq((char *)name, "guest") && name[15] == 0);
    check_eq("prctl EINVAL", sys6(SYS_prctl, 99, 0, 0, 0, 0, 0), -EINVAL);
    check_eq("prctl EFAULT", sys6(SYS_prctl, PR_SET_NAME, 1, 0, 0, 0, 0), -EFAULT);

    u32 cpu = 9, node = 9;
    check("getcpu", sys6(SYS_getcpu, (u64)&cpu, (u64)&node, 0, 0, 0, 0) == 0 && cpu == 0 && node == 0);
    check_eq("getcpu EFAULT", sys6(SYS_getcpu, 1, 0, 0, 0, 0, 0), -EFAULT);

    u64 mask = 1, got = 99, zero = 0;
    check_eq("sched_setaffinity", sys6(SYS_sched_setaffinity, 0, 8, (u64)&mask, 0, 0, 0), 0);
    check_eq("sched_setaffinity ESRCH", sys6(SYS_sched_setaffinity, 2, 8, (u64)&mask, 0, 0, 0), -ESRCH);
    check_eq("sched_setaffinity EINVAL", sys6(SYS_sched_setaffinity, 0, 8, (u64)&zero, 0, 0, 0), -EINVAL);
    check("sched_getaffinity", sys6(SYS_sched_getaffinity, 0, 8, (u64)&got, 0, 0, 0) == 8 && got == 1);
    check_eq("sched_getaffinity EINVAL", sys6(SYS_sched_getaffinity, 0, 4, (u64)&got, 0, 0, 0), -EINVAL);

    u64 rlim[2] = {0, 0};
    check("prlimit64", sys6(SYS_prlimit64, 0, RLIMIT_STACK, 0, (u64)rlim, 0, 0) == 0 && rlim[0] == STACK_SIZE && rlim[1] == STACK_SIZE);
    check_eq("prlimit64 EINVAL", sys6(SYS_prlimit64, 0, RLIMIT_RTTIME, 0, (u64)rlim, 0, 0), -EINVAL);
    check_eq("prlimit64 ESRCH", sys6(SYS_prlimit64, 2, RLIMIT_STACK, 0, (u64)rlim, 0, 0), -ESRCH);
    rlim[0] = 0;
    check("getrlimit", sys6(SYS_getrlimit, RLIMIT_STACK, (u64)rlim, 0, 0, 0, 0) == 0 && rlim[0] == STACK_SIZE && rlim[1] == STACK_SIZE);
    check_eq("getrlimit EINVAL", sys6(SYS_getrlimit, RLIMIT_RTTIME, (u64)rlim, 0, 0, 0, 0), -EINVAL);
    check_eq("getrlimit EFAULT", sys6(SYS_getrlimit, RLIMIT_STACK, 1, 0, 0, 0, 0), -EFAULT);
    check("getrlimit RLIMIT_AS", sys6(SYS_getrlimit, RLIMIT_AS, (u64)rlim, 0, 0, 0, 0) == 0 && rlim[0] == (u64)-1 && rlim[1] == (u64)-1);

    /* a guest may lower its own limits, but the lowered hard limit is one-way */
    u64 lower[2] = {64, 128};
    u64 raise[2] = {128, 256};
    u64 backwards[2] = {200, 100};
    check_eq("setrlimit", sys6(SYS_setrlimit, RLIMIT_NOFILE, (u64)lower, 0, 0, 0, 0), 0);
    check("getrlimit lowered", sys6(SYS_getrlimit, RLIMIT_NOFILE, (u64)rlim, 0, 0, 0, 0) == 0 && rlim[0] == 64 && rlim[1] == 128);
    check_eq("setrlimit EPERM", sys6(SYS_setrlimit, RLIMIT_NOFILE, (u64)raise, 0, 0, 0, 0), -EPERM);
    check_eq("setrlimit EINVAL", sys6(SYS_setrlimit, RLIMIT_NOFILE, (u64)backwards, 0, 0, 0, 0), -EINVAL);
    check_eq("prlimit64 EPERM", sys6(SYS_prlimit64, 0, RLIMIT_NOFILE, (u64)raise, 0, 0, 0), -EPERM);
    /* the exact boundary: soft == hard is accepted, soft == hard + 1 is EINVAL */
    u64 exact[2] = {128, 128};
    u64 off_by_one[2] = {129, 128};
    check_eq("setrlimit exact boundary", sys6(SYS_setrlimit, RLIMIT_NOFILE, (u64)exact, 0, 0, 0, 0), 0);
    check_eq("setrlimit off by one", sys6(SYS_setrlimit, RLIMIT_NOFILE, (u64)off_by_one, 0, 0, 0, 0), -EINVAL);

    check_eq("ioctl", sys6(SYS_ioctl, 1, 0x5401, 0, 0, 0, 0), -ENOTTY);
    check_eq("ioctl EBADF", sys6(SYS_ioctl, 99, 0, 0, 0, 0, 0), -EBADF);
    /* AF_INET6: only AF_INET and AF_UNIX stream sockets exist (tests/linux-elf/libc/sockets.c) */
    check_eq("socket", sys6(SYS_socket, 10, 1, 0, 0, 0, 0), -EAFNOSUPPORT);
    check_eq("sendfile", sys6(SYS_sendfile, 1, 0, 0, 1, 0, 0), -EINVAL);

    u64 clone_args[11];
    for (int i = 0; i < 11; i++) clone_args[i] = 0;
    check_eq("clone3", sys6(SYS_clone3, (u64)clone_args, 88, 0, 0, 0, 0), -ENOSYS);
}

static void memory_checks(void) {
    i64 base = sys6(SYS_mmap, 0, 8192, PROT_RW, MAP_PRIVATE_ANON, (u64)-1, 0);
    check("mmap for mremap", base > 0);
    if (base <= 0) return;
    u8 *m = (u8 *)base;
    m[0] = 0x5a;
    check("mremap shrink", sys6(SYS_mremap, (u64)m, 8192, 4096, 0, 0, 0) == base && m[0] == 0x5a);
    check_eq("mremap ENOMEM", sys6(SYS_mremap, (u64)m, 4096, 8192, 0, 0, 0), -ENOMEM);
    i64 grown = sys6(SYS_mremap, (u64)m, 4096, 8192, MREMAP_MAYMOVE, 0, 0);
    check("mremap", grown > 0 && ((u8 *)grown)[0] == 0x5a);
    if (grown <= 0) return;
    ((u8 *)grown)[4096] = 0x11;
    check("mremap moved", ((u8 *)grown)[4096] == 0x11);
    check_eq("mremap EINVAL", sys6(SYS_mremap, (u64)grown, 8192, 16384, 2, 0, 0), -EINVAL);
    check_eq("madvise", sys6(SYS_madvise, (u64)grown, 4096, MADV_DONTNEED, 0, 0, 0), 0);
    check("madvise zeroes", ((u8 *)grown)[0] == 0 && ((u8 *)grown)[4096] == 0x11);
    check_eq("madvise EINVAL", sys6(SYS_madvise, (u64)grown + 1, 4096, 0, 0, 0, 0), -EINVAL);
}

static int names_are(u8 *buf, i64 n, const char *a, int ta, const char *b, int tb, const char *c, int tc, const char *d, int td) {
    const char *want[4] = {a, b, c, d};
    int types[4] = {ta, tb, tc, td};
    int seen = 0;
    i64 off = 0;
    while (off + 19 <= n) {
        unsigned reclen = buf[off + 16] | (buf[off + 17] << 8);
        if (reclen < 19 || off + (i64)reclen > n || seen == 4) return 0;
        if (!streq((char *)buf + off + 19, want[seen]) || buf[off + 18] != types[seen]) return 0;
        seen++;
        off += reclen;
    }
    return seen == 4 && off == n;
}

static void file_checks(void) {
    i64 a = open_at("/tmp/a.txt", O_RDWR | O_CREAT | O_TRUNC, 0644);
    i64 b = open_at("/tmp/b.txt", O_RDWR | O_CREAT | O_TRUNC, 0644);
    check("create listings", a >= 0 && b >= 0);
    if (a >= 0) sys3(SYS_close, a, 0, 0);
    if (b >= 0) sys3(SYS_close, b, 0, 0);

    i64 dir = open_at("/tmp", O_RDONLY | O_DIRECTORY, 0);
    u8 dents[512];
    i64 n = sys6(SYS_getdents64, (u64)dir, (u64)dents, sizeof dents, 0, 0, 0);
    check("getdents64", dir >= 0 && names_are(dents, n, ".", 4, "..", 4, "a.txt", 8, "b.txt", 8));
    check_eq("getdents64 end", sys6(SYS_getdents64, (u64)dir, (u64)dents, sizeof dents, 0, 0, 0), 0);
    check_eq("getdents64 ENOTDIR", sys6(SYS_getdents64, 1, (u64)dents, sizeof dents, 0, 0, 0), -ENOTDIR);
    check_eq("getdents64 EBADF", sys6(SYS_getdents64, 99, (u64)dents, sizeof dents, 0, 0, 0), -EBADF);

    i64 fd = open_at("/tmp/data.bin", O_RDWR | O_CREAT | O_TRUNC, 0644);
    check("open data", fd >= 0);
    if (fd < 0) return;
    check_eq("write data", sys3(SYS_write, fd, "hello", 5), 5);
    check_eq("lseek end", sys6(SYS_lseek, (u64)fd, 0, SEEK_END, 0, 0, 0), 5);
    check_eq("lseek set", sys6(SYS_lseek, (u64)fd, 0, SEEK_SET, 0, 0, 0), 0);

    struct { void *base; u64 len; } iov[2];
    char p[2], q[3];
    iov[0].base = p;
    iov[0].len = 2;
    iov[1].base = q;
    iov[1].len = 3;
    check("readv", sys6(SYS_readv, (u64)fd, (u64)iov, 2, 0, 0, 0) == 5 && p[0] == 'h' && p[1] == 'e' && q[0] == 'l' && q[1] == 'l' && q[2] == 'o');
    check_eq("readv EINVAL", sys6(SYS_readv, (u64)fd, (u64)iov, 1025, 0, 0, 0), -EINVAL);
    check_eq("readv EBADF", sys6(SYS_readv, 99, (u64)iov, 1, 0, 0, 0), -EBADF);

    check_eq("pwrite64", sys6(SYS_pwrite64, (u64)fd, (u64)"XY", 2, 0, 0, 0), 2);
    check_eq("pwrite64 keeps offset", sys6(SYS_lseek, (u64)fd, 0, SEEK_CUR, 0, 0, 0), 5);
    check_eq("lseek", sys6(SYS_lseek, (u64)fd, 0, SEEK_SET, 0, 0, 0), 0);
    char back[5];
    check("pread back", sys6(SYS_pread64, (u64)fd, (u64)back, 5, 0, 0, 0) == 5 && back[0] == 'X' && back[1] == 'Y' && back[2] == 'l');
    check_eq("pwrite64 ESPIPE", sys6(SYS_pwrite64, 1, (u64)"Z", 1, 0, 0, 0), -ESPIPE);
    check_eq("lseek ESPIPE", sys6(SYS_lseek, 1, 0, SEEK_SET, 0, 0, 0), -ESPIPE);
    check_eq("lseek EINVAL", sys6(SYS_lseek, (u64)fd, (u64)(i64)-1, SEEK_SET, 0, 0, 0), -EINVAL);
    check_eq("lseek EBADF", sys6(SYS_lseek, 99, 0, SEEK_SET, 0, 0, 0), -EBADF);

    check_eq("ftruncate", sys6(SYS_ftruncate, (u64)fd, 2, 0, 0, 0, 0), 0);
    check_eq("ftruncate size", sys6(SYS_lseek, (u64)fd, 0, SEEK_END, 0, 0, 0), 2);
    check_eq("ftruncate grow", sys6(SYS_ftruncate, (u64)fd, 4, 0, 0, 0, 0), 0);
    u8 tail[2] = {0xff, 0xff};
    check("ftruncate zeros", sys6(SYS_pread64, (u64)fd, (u64)tail, 2, 2, 0, 0) == 2 && tail[0] == 0 && tail[1] == 0);
    i64 ro = open_at("/tmp/data.bin", O_RDONLY, 0);
    check_eq("ftruncate EINVAL", sys6(SYS_ftruncate, (u64)ro, 1, 0, 0, 0, 0), -EINVAL);
    check_eq("ftruncate EBADF", sys6(SYS_ftruncate, 99, 1, 0, 0, 0, 0), -EBADF);

    struct { int fd; short events, revents; } poll;
    poll.fd = (int)fd;
    poll.events = POLLIN | POLLOUT;
    poll.revents = 0;
    check("ppoll", sys6(SYS_ppoll, (u64)&poll, 1, 0, 0, 0, 0) == 1 && poll.revents == (POLLIN | POLLOUT));
    struct { u64 sec, nsec; } badt = {0, 1000000000};
    check_eq("ppoll EINVAL", sys6(SYS_ppoll, 0, 0, (u64)&badt, 0, 0, 0), -EINVAL);
    check_eq("ppoll nfds", sys6(SYS_ppoll, 0, 1025, 0, 0, 0, 0), -EINVAL);

    u8 st[128];
    check_eq("fstat", sys6(SYS_fstat, (u64)fd, (u64)st, 0, 0, 0, 0), 0);
    check("fstat file", (rd32(st + 16) & 0170000) == 0100000 && rd64(st + 48) == 4);
    check_eq("fstat stdout", sys6(SYS_fstat, 1, (u64)st, 0, 0, 0, 0), 0);
    check("fstat tty", rd32(st + 16) == 020620);
    check_eq("fstat EBADF", sys6(SYS_fstat, 99, (u64)st, 0, 0, 0, 0), -EBADF);
    check_eq("newfstatat", x6(SYS_newfstatat, (u64)AT_FDCWD, (u64)"/tmp", (u64)st, 0), 0);
    check("newfstatat dir", rd32(st + 16) == 041777 && rd64(st + 48) == 4096);
    check_eq("newfstatat ENOENT", x6(SYS_newfstatat, (u64)AT_FDCWD, (u64)"/tmp/missing", (u64)st, 0), -ENOENT);
    check_eq("newfstatat EFAULT", x6(SYS_newfstatat, (u64)AT_FDCWD, 1, (u64)st, 0), -EFAULT);

    u8 fs[120];
    check_eq("statfs", x6(SYS_statfs, (u64)"/tmp", (u64)fs, 0, 0), 0);
    check("statfs tmpfs", rd64(fs) == 0x01021994 && rd64(fs + 8) == 4096);
    check_eq("statfs ENOENT", x6(SYS_statfs, (u64)"/no/such", (u64)fs, 0, 0), -ENOENT);
    check_eq("statfs EFAULT", x6(SYS_statfs, 1, (u64)fs, 0, 0), -EFAULT);
    check_eq("fstatfs", x6(SYS_fstatfs, 1, (u64)fs, 0, 0), 0);
    check("fstatfs devpts", rd64(fs) == 0x1cd1);
    check_eq("fstatfs EBADF", x6(SYS_fstatfs, 99, (u64)fs, 0, 0), -EBADF);

    u8 cwd[64];
    check_eq("getcwd", sys6(SYS_getcwd, (u64)cwd, sizeof cwd, 0, 0, 0, 0), 2);
    check("getcwd root", streq((char *)cwd, "/"));
    check_eq("chdir", sys6(SYS_chdir, (u64)"/tmp", 0, 0, 0, 0, 0), 0);
    check_eq("getcwd tmp", sys6(SYS_getcwd, (u64)cwd, sizeof cwd, 0, 0, 0, 0), 5);
    check("getcwd text", streq((char *)cwd, "/tmp"));
    check_eq("getcwd ERANGE", sys6(SYS_getcwd, (u64)cwd, 4, 0, 0, 0, 0), -ERANGE);
    check_eq("chdir ENOTDIR", sys6(SYS_chdir, (u64)"/tmp/a.txt", 0, 0, 0, 0, 0), -ENOTDIR);
    check_eq("chdir ENOENT", sys6(SYS_chdir, (u64)"/no/such", 0, 0, 0, 0, 0), -ENOENT);
    check_eq("fchdir", sys6(SYS_fchdir, (u64)dir, 0, 0, 0, 0, 0), 0);
    check_eq("fchdir ENOTDIR", sys6(SYS_fchdir, (u64)fd, 0, 0, 0, 0, 0), -ENOTDIR);
    check_eq("fchdir EBADF", sys6(SYS_fchdir, 99, 0, 0, 0, 0, 0), -EBADF);

    check_eq("faccessat", x6(SYS_faccessat, (u64)AT_FDCWD, (u64)"/tmp/a.txt", 0, 0), 0);
    check_eq("faccessat ENOENT", x6(SYS_faccessat, (u64)AT_FDCWD, (u64)"/tmp/missing", 0, 0), -ENOENT);
    check_eq("faccessat EFAULT", x6(SYS_faccessat, (u64)AT_FDCWD, 1, 0, 0), -EFAULT);
    check_eq("faccessat2", x6(SYS_faccessat2, (u64)AT_FDCWD, (u64)"/tmp", 0, 0), 0);
    check_eq("faccessat2 ENOENT", x6(SYS_faccessat2, (u64)AT_FDCWD, (u64)"/tmp/missing", 4, 0), -ENOENT);

    check_eq("unlinkat", x6(SYS_unlinkat, (u64)AT_FDCWD, (u64)"/tmp/b.txt", 0, 0), 0);
    check_eq("unlinkat gone", open_at("/tmp/b.txt", O_RDONLY, 0), -ENOENT);
    check_eq("unlinkat ENOENT", x6(SYS_unlinkat, (u64)AT_FDCWD, (u64)"/tmp/b.txt", 0, 0), -ENOENT);
    check_eq("unlinkat EPERM", x6(SYS_unlinkat, (u64)AT_FDCWD, (u64)"/tmp", 0, 0), -EPERM);

    i64 dupfd = sys6(SYS_dup, (u64)fd, 0, 0, 0, 0, 0);
    check("dup", dupfd >= 3);
    if (dupfd >= 3) {
        sys6(SYS_lseek, (u64)fd, 0, SEEK_SET, 0, 0, 0);
        char one = 0, two = 0;
        /* shared offset: a byte from the duplicate consumes it for the original too */
        sys3(SYS_read, dupfd, &one, 1);
        sys3(SYS_read, fd, &two, 1);
        check("dup offset", one == 'X' && two == 'Y');
    }
    check_eq("dup EBADF", sys6(SYS_dup, 99, 0, 0, 0, 0, 0), -EBADF);
    check_eq("dup3", sys6(SYS_dup3, (u64)fd, 10, O_CLOEXEC, 0, 0, 0), 10);
    check_eq("fcntl getfd", sys6(SYS_fcntl, 10, F_GETFD, 0, 0, 0, 0), 1);
    check_eq("fcntl setfl", sys6(SYS_fcntl, (u64)fd, F_SETFL, O_APPEND, 0, 0, 0), 0);
    check("fcntl getfl", (sys6(SYS_fcntl, 10, F_GETFL, 0, 0, 0, 0) & O_APPEND) == O_APPEND);
    check_eq("dup3 EINVAL", sys6(SYS_dup3, (u64)fd, (u64)fd, 0, 0, 0, 0), -EINVAL);
    check_eq("dup3 EBADF", sys6(SYS_dup3, 99, 11, 0, 0, 0, 0), -EBADF);
    check_eq("fcntl EINVAL", sys6(SYS_fcntl, (u64)fd, F_DUPFD, 5000, 0, 0, 0), -EINVAL);

    const char *key = "user.k";
    check_eq("setxattr", x6(5, (u64)"/tmp/a.txt", (u64)key, (u64)"v", 1), -EOPNOTSUPP);
    check_eq("lsetxattr", x6(6, (u64)"/tmp/a.txt", (u64)key, (u64)"v", 1), -EOPNOTSUPP);
    check_eq("fsetxattr", x6(7, (u64)fd, (u64)key, (u64)"v", 1), -EOPNOTSUPP);
    check_eq("getxattr", x6(8, (u64)"/tmp/a.txt", (u64)key, (u64)cwd, 16), -ENODATA);
    check_eq("lgetxattr", x6(9, (u64)"/tmp/a.txt", (u64)key, (u64)cwd, 16), -ENODATA);
    check_eq("fgetxattr", x6(10, (u64)fd, (u64)key, (u64)cwd, 16), -ENODATA);
    check_eq("listxattr", x6(11, (u64)"/tmp/a.txt", (u64)cwd, 16, 0), 0);
    check_eq("llistxattr", x6(12, (u64)"/tmp/a.txt", (u64)cwd, 16, 0), 0);
    check_eq("flistxattr", x6(13, (u64)fd, (u64)cwd, 16, 0), 0);
    check_eq("removexattr", x6(14, (u64)"/tmp/a.txt", (u64)key, 0, 0), -ENODATA);
    check_eq("lremovexattr", x6(15, (u64)"/tmp/a.txt", (u64)key, 0, 0), -ENODATA);
    check_eq("fremovexattr", x6(16, (u64)fd, (u64)key, 0, 0), -ENODATA);
    check_eq("setxattr ENOENT", x6(5, (u64)"/tmp/missing", (u64)key, (u64)"v", 1), -ENOENT);
    check_eq("flistxattr EBADF", x6(13, 99, (u64)cwd, 16, 0), -EBADF);

    char link[16];
    for (int i = 0; i < 16; i++) link[i] = 0;
    check_eq("readlinkat EINVAL", x6(SYS_readlinkat, (u64)AT_FDCWD, (u64)"/tmp/a.txt", (u64)link, 16), -EINVAL);
    check_eq("readlinkat ENOENT", x6(SYS_readlinkat, (u64)AT_FDCWD, (u64)"/no/such", (u64)link, 16), -ENOENT);
    check_eq("readlinkat bufsiz", x6(SYS_readlinkat, (u64)AT_FDCWD, (u64)"/tmp/a.txt", (u64)link, 0), -EINVAL);

    if (ro >= 0) sys3(SYS_close, ro, 0, 0);
    sys3(SYS_close, fd, 0, 0);
    if (dir >= 0) sys3(SYS_close, dir, 0, 0);
}

static void root_checks(void) {
    char buf[16];
    for (int i = 0; i < 16; i++) buf[i] = 0;
    i64 n = x6(SYS_readlinkat, (u64)AT_FDCWD, (u64)"/link", (u64)buf, 16);
    check("readlinkat", n == 6 && streq(buf, "inside"));
    check_eq("setxattr EROFS", x6(5, (u64)"/motd", (u64)"user.k", (u64)"v", 1), -EROFS);
    check_eq("removexattr EROFS", x6(14, (u64)"/motd", (u64)"user.k", 0, 0), -EROFS);
    check_eq("faccessat root", x6(SYS_faccessat, (u64)AT_FDCWD, (u64)"/motd", 0, 0), 0);
    check_eq("faccessat EROFS", x6(SYS_faccessat, (u64)AT_FDCWD, (u64)"/motd", 2, 0), -EROFS);
    check_eq("faccessat EACCES", x6(SYS_faccessat, (u64)AT_FDCWD, (u64)"/motd", 1, 0), -EACCES);
}

static void signal_checks(void) {
    u64 set = 0, old = 1;
    check("rt_sigprocmask", sys6(SYS_rt_sigprocmask, SIG_SETMASK, (u64)&set, (u64)&old, 8, 0, 0) == 0 && old == 0);
    check_eq("rt_sigprocmask EINVAL", sys6(SYS_rt_sigprocmask, 0, (u64)&set, 0, 4, 0, 0), -EINVAL);
    check_eq("rt_sigprocmask EFAULT", sys6(SYS_rt_sigprocmask, SIG_SETMASK, 1, 0, 8, 0, 0), -EFAULT);
    check_eq("tkill", sys6(SYS_tkill, 1, 0, 0, 0, 0, 0), 0);
    check_eq("tkill ESRCH", sys6(SYS_tkill, 2, 6, 0, 0, 0, 0), -ESRCH);
    check_eq("tkill EINVAL", sys6(SYS_tkill, 1, 65, 0, 0, 0, 0), -EINVAL);
    check_eq("tgkill", sys6(SYS_tgkill, 1, 1, 0, 0, 0, 0), 0);
    check_eq("tgkill ESRCH", sys6(SYS_tgkill, 1, 2, 6, 0, 0, 0), -ESRCH);
    check_eq("tgkill EINVAL", sys6(SYS_tgkill, 0, 1, 6, 0, 0, 0), -EINVAL);
}

static int argv_is_root(u64 argc, char **argv) {
    return argc > 1 && streq(argv[1], "root");
}

void cmain(u64 *sp) {
    u64 argc = sp[0];
    char **argv = (char **)(sp + 1);
    time_checks();
    random_and_uname();
    ids_and_scheduler();
    memory_checks();
    file_checks();
    if (argv_is_root(argc, argv)) root_checks();
    signal_checks();
    if (failed) quit(1);
    put("done\n");
    /* Default action of SIGABRT: the process dies with status 128 + 6. */
    sys6(SYS_tgkill, 1, 1, 6, 0, 0, 0);
    put("tgkill fatal: WRONG\n");
    quit(2);
}

void __attribute__((naked)) _start(void) { __asm__ volatile("mov x0, sp\n bl cmain"); }
