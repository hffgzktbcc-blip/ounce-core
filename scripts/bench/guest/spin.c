/* Control workload: fixed-count arithmetic loop, no fork/exec/clone.
 * Instruction and syscall counts for a given N must not move when only
 * process creation changes; if spin moves, the change is global (decoder,
 * runner, libc startup), not fork/exec. Sum is printed so wrong results
 * are visible. Built by scripts/bench/exec_chain_bench.py. */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc != 2)
        return 2;
    uint64_t n = strtoull(argv[1], NULL, 10);
    uint64_t x = 0x9e3779b97f4a7c15ULL;
    for (uint64_t i = 0; i < n; i++) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x += i;
    }
    char buf[96];
    int len = snprintf(buf, sizeof buf, "spin ok n=%llu sum=%llu\n",
                       (unsigned long long)n, (unsigned long long)x);
    if (len < 0 || write(1, buf, (size_t)len) != len)
        return 6;
    return 0;
}
