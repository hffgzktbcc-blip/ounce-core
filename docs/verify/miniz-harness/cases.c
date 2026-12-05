/* Differential verification harness for richgel999/miniz (MIT).
   Tests deflate/inflate round-trips across levels 0, 1, 6, 9, CRC-32,
   Adler-32, and in-memory ZIP archive creation & extraction. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "miniz.h"

static unsigned long long fnv1a(const void *data, size_t len) {
    const unsigned char *p = (const unsigned char *)data;
    unsigned long long h = 0xcbf29ce484222325ULL;
    for (size_t i = 0; i < len; i++) {
        h ^= p[i];
        h *= 0x100000001b3ULL;
    }
    return h;
}

int run_cases(FILE *o) {
    int fails = 0;

    /* Deterministic 4096-byte mixed pattern */
    unsigned char src[4096];
    unsigned int x = 0x12345678u;
    for (size_t i = 0; i < sizeof(src); i++) {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        src[i] = (i & 3) ? (unsigned char)(i * 7 + 13) : (unsigned char)(x & 0xff);
    }

    mz_ulong crc = mz_crc32(MZ_CRC32_INIT, src, sizeof(src));
    mz_ulong adler = mz_adler32(MZ_ADLER32_INIT, src, sizeof(src));
    fprintf(o, "crc32=%08lx adler32=%08lx\n", (unsigned long)crc, (unsigned long)adler);

    /* 1. Compress + decompress across levels 0, 1, 6, 9 */
    const int levels[] = { 0, 1, 6, 9 };
    for (int li = 0; li < 4; li++) {
        int lvl = levels[li];
        mz_ulong clen = mz_compressBound(sizeof(src));
        unsigned char *cbuf = (unsigned char *)malloc(clen);
        unsigned char *dbuf = (unsigned char *)malloc(sizeof(src));
        mz_ulong dlen = sizeof(src);
        int rc1 = mz_compress2(cbuf, &clen, src, sizeof(src), lvl);
        int rc2 = mz_uncompress(dbuf, &dlen, cbuf, clen);
        if (rc1 != MZ_OK || rc2 != MZ_OK || dlen != sizeof(src) || memcmp(src, dbuf, sizeof(src)) != 0) {
            fails++;
        }
        fprintf(o, "lvl%d rc=%d,%d clen=%lu hash=%016llx\n",
                lvl, rc1, rc2, (unsigned long)clen, fnv1a(cbuf, clen));
        free(cbuf);
        free(dbuf);
    }

    /* 2. In-memory ZIP archive write + read back */
    mz_zip_archive zw;
    memset(&zw, 0, sizeof(zw));
    void *zip_buf = NULL;
    size_t zip_size = 0;
    if (!mz_zip_writer_init_heap(&zw, 0, 0)) fails++;
    if (!mz_zip_writer_add_mem(&zw, "a.bin", src, 1024, MZ_DEFAULT_COMPRESSION)) fails++;
    if (!mz_zip_writer_add_mem(&zw, "b.bin", src + 1024, 3072, MZ_BEST_COMPRESSION)) fails++;
    if (!mz_zip_writer_finalize_heap_archive(&zw, &zip_buf, &zip_size)) fails++;
    mz_zip_writer_end(&zw);

    mz_zip_archive zr;
    memset(&zr, 0, sizeof(zr));
    if (!mz_zip_reader_init_mem(&zr, zip_buf, zip_size, 0)) fails++;
    mz_uint nfiles = mz_zip_reader_get_num_files(&zr);
    size_t out_sz = 0;
    void *ext_b = mz_zip_reader_extract_file_to_heap(&zr, "b.bin", &out_sz, 0);
    if (!ext_b || out_sz != 3072 || memcmp(ext_b, src + 1024, 3072) != 0) fails++;
    mz_free(ext_b);
    mz_zip_reader_end(&zr);
    mz_free(zip_buf);

    fprintf(o, "zip_files=%u zip_size=%lu zip_hash=%016llx fails=%d\n",
            (unsigned)nfiles, (unsigned long)zip_size, fnv1a(src, sizeof(src)), fails);
    return fails;
}
