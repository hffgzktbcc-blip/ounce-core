/* Ounce-Core heavyweight workloads: shared helpers (first-party, MIT).
 * Deterministic input generation and a 64-bit FNV-1a digest, so a run prints exact values that a
 * native run of the same ELF must reproduce byte for byte. No time, randomness or host state is read. */
#ifndef HEAVY_COMMON_H
#define HEAVY_COMMON_H
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint64_t heavy_rng = 0x9E3779B97F4A7C15ull;
static inline uint64_t heavy_next(void) { /* xorshift64* */
    heavy_rng ^= heavy_rng >> 12; heavy_rng ^= heavy_rng << 25; heavy_rng ^= heavy_rng >> 27;
    return heavy_rng * 0x2545F4914F6CDD1Dull;
}
static inline uint64_t heavy_fnv(uint64_t h, const void *p, size_t n) {
    const unsigned char *b = p;
    for (size_t i = 0; i < n; i++) { h ^= b[i]; h *= 0x100000001B3ull; }
    return h;
}
#define HEAVY_FNV_INIT 0xCBF29CE484222325ull

/* Text-like data: words from a fixed vocabulary, numbers and punctuation, so it compresses like logs. */
static void heavy_fill_text(unsigned char *buf, size_t n) {
    static const char *words[] = {"error", "request", "latency", "user", "session", "ok", "GET", "POST",
        "/api/v1/items", "timeout", "cache", "miss", "hit", "db", "shard", "replica", "commit", "rollback"};
    size_t i = 0;
    while (i < n) {
        uint64_t r = heavy_next();
        char tmp[48];
        int len;
        switch (r & 3) {
        case 0: case 1: len = snprintf(tmp, sizeof tmp, "%s ", words[(r >> 8) % 18]); break;
        case 2: len = snprintf(tmp, sizeof tmp, "%llu ", (unsigned long long)((r >> 16) % 100000)); break;
        default: len = snprintf(tmp, sizeof tmp, "%s\n", (r >> 20) & 1 ? "." : ";"); break;
        }
        for (int k = 0; k < len && i < n; k++) buf[i++] = (unsigned char)tmp[k];
    }
}

static size_t heavy_arg_mb(int argc, char **argv, size_t dflt) {
    return argc > 1 ? (size_t)strtoull(argv[1], NULL, 10) : dflt;
}
#endif
