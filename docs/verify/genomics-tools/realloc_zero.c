/* Zig 0.17.1 returns NULL from realloc(NULL, 0) for aarch64-linux-musl; musl and glibc return a
 * pointer, and bwa mem treats NULL as out of memory on a read with no seed chain. */
#include <stddef.h>
void *__real_realloc(void *, size_t);
void *__wrap_realloc(void *p, size_t n) { return __real_realloc(p, n ? n : 1); }
