/* Heavyweight workload: zstd round trip over N MiB of generated text (first-party driver, MIT).
 * Usage: heavy_zstd [MiB] (default 256). Compresses at level 3 in one call, decompresses, checks the
 * round trip, and prints sizes and digests of the input and the compressed frame. */
#include "heavy_common.h"
#include "zstd.h"

int main(int argc, char **argv) {
    size_t n = heavy_arg_mb(argc, argv, 256) << 20;
    unsigned char *in = malloc(n), *back = malloc(n);
    size_t cap = ZSTD_compressBound(n);
    unsigned char *z = malloc(cap);
    if (!in || !back || !z) { puts("alloc failed"); return 1; }
    heavy_fill_text(in, n);
    printf("input %zu bytes fnv %016llx\n", n, (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, in, n));
    size_t zn = ZSTD_compress(z, cap, in, n, 3);
    if (ZSTD_isError(zn)) { printf("compress error %s\n", ZSTD_getErrorName(zn)); return 1; }
    printf("compressed %zu bytes fnv %016llx\n", zn, (unsigned long long)heavy_fnv(HEAVY_FNV_INIT, z, zn));
    size_t bn = ZSTD_decompress(back, n, z, zn);
    if (ZSTD_isError(bn) || bn != n || memcmp(in, back, n)) { puts("round trip FAILED"); return 1; }
    puts("round trip ok");
    return 0;
}
