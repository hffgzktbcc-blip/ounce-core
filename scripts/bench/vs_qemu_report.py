#!/usr/bin/env python3
"""Aggregate the records written by vs_qemu.sh into results.json and RESULTS.md.

Called by vs_qemu.sh with the B_* environment variables set. The parity rule is
the settled 12 Dec one: a run needs an outside oracle (native AArch64 hardware
first, qemu-aarch64 second). Engine agreement is regression evidence only, so
when neither oracle is present the interpreter is not an independent reference:
that run is labelled a self-comparison and the script exits non-zero instead of
reporting green parity.
"""
import json
import os
import statistics
import sys

REFERENCE_ORDER = ('native', 'qemu', 'interpreter')


def reference_engine(engines):
    """First available engine in preference order, or None when none ran."""
    for engine in REFERENCE_ORDER:
        if engine in engines:
            return engine
    return None


def is_self_comparison(engines):
    """True when the only reference left is the interpreter (not independent)."""
    return reference_engine(engines) == 'interpreter'


def aggregate(rows, engines, workloads):
    """Return (errors, summary, self_comparisons) for the recorded rows."""
    errors, summary, self_comparisons = [], {}, []
    ref_engine = reference_engine(engines)
    for h in workloads:
        ref_rows = [r for r in rows if r['workload'] == h and r['engine'] == ref_engine]
        ref = ref_rows[0]['stdout_sha256'] if ref_rows else None
        independent = ref_engine != 'interpreter'
        summary[h] = {}
        for e in engines:
            rs = [r for r in rows if r['workload'] == h and r['engine'] == e]
            bad = [r for r in rs if r['exit_code'] != 0]
            diff = sorted({r['stdout_sha256'] for r in rs if r['stdout_sha256'] != ref})
            if bad:
                errors.append(f'{h}/{e}: {len(bad)} run(s) exited non-zero')
            if diff:
                errors.append(f'{h}/{e}: stdout sha256 differs from {ref_engine} reference ({ref})')
            fbs = [r['tier4_fallback'] for r in rs if r['tier4_fallback'] is not None]
            if diff or bad:
                parity = 'FAILED'
            elif independent:
                parity = 'identical'
            else:
                parity = 'self-comparison'
            summary[h][e] = dict(median_wall_ms=statistics.median([r['wall_ms'] for r in rs]),
                                 peak_rss_kb=max(r['peak_rss_kb'] for r in rs),
                                 stdout_sha256=rs[0]['stdout_sha256'],
                                 tier4_fallbacks=sum(fbs) if fbs else None,
                                 parity=parity)
        summary[h]['_reference'] = ref_engine
        if not independent:
            summary[h]['_self_comparison'] = True
            self_comparisons.append(h)
    return errors, summary, self_comparisons


def ratio(a, b):
    return '—' if a is None or b is None or b == 0 else f'{a / b:.2f}×'


def render_markdown(doc):
    metadata = doc['metadata']
    workloads, engines, summary, errors = doc['workloads'], doc['engines'], doc['summary'], doc['errors']
    md = ['# ounce-core vs native and qemu-aarch64', '',
          f"- Host: {metadata['cpu']} ({metadata['os']})",
          f"- Commit: `{metadata['sha']}`{' (dirty tree)' if metadata['dirty'] else ''}",
          f"- Tools: ounce-core {metadata['ounce_core']}; qemu: {metadata['qemu_aarch64']}; zig {metadata['zig']}",
          f"- Runs per cell: {doc['runs']}; time is the median wall clock (includes startup and ELF load); RSS is the peak over runs.",
          f"- Parity: {'every stdout SHA-256 matched the reference' if not errors else 'FAILED, see below'}. Reference per workload: native, else qemu-aarch64, else interpreter.",
          '- "vs native" and "vs qemu" are engine time ÷ that engine\'s time: above 1× is slower, below 1× is faster. "—" means that engine did not run on this host.',
          '- Fallbacks: the Tier-4 report\'s `silent_fallback` flag, summed over runs. Engines share one decoder, so agreement is regression evidence, not proof.']
    if doc['self_comparison']:
        md += ['', f"- SELF-COMPARISON: no native AArch64 or qemu-aarch64 was available, so the interpreter output is the "
               f"baseline for {', '.join(doc['self_comparisons'])}. That is not an independent parity check; exit code is non-zero."]
    md.append('')
    for h in workloads:
        s = summary[h]
        nat = s.get('native', {}).get('median_wall_ms')
        q = s.get('qemu', {}).get('median_wall_ms')
        md += [f'## {h}', '', '| Engine | Median ms | Peak RSS KB | vs native | vs qemu | Tier-4 fallbacks | stdout SHA-256 (first 12) |',
               '| :--- | ---: | ---: | ---: | ---: | ---: | :--- |']
        for e in engines:
            c = s[e]
            fb = '—' if c['tier4_fallbacks'] is None else str(c['tier4_fallbacks'])
            md.append(f"| {e} | {c['median_wall_ms']:g} | {c['peak_rss_kb']} | {ratio(c['median_wall_ms'], nat)} | {ratio(c['median_wall_ms'], q)} | {fb} | `{c['stdout_sha256'][:12]}` |")
        if s.get('_self_comparison'):
            md.append('')
            md.append('_Self-comparison: interpreter is the baseline, not an independent reference._')
        md.append('')
    if errors:
        md += ['## Parity failures', ''] + [f'- {x}' for x in errors] + ['']
    return '\n'.join(md)


def main():
    out = os.environ['B_OUT']
    rows = []
    for line in open(out + '/raw/records.tsv'):
        h, e, n, ms, rss, sha, fb, rc = line.rstrip('\n').split('\t')
        rows.append(dict(workload=h, engine=e, run=int(n), wall_ms=round(int(ms) / 1000, 1),
                         peak_rss_kb=int(rss), stdout_sha256=sha,
                         tier4_fallback=None if fb == '-' else int(fb), exit_code=int(rc)))
    workloads = os.environ['B_WORKLOADS'].split()
    engines = os.environ['B_ENGINES'].split()
    allow_self = os.environ.get('B_ALLOW_SELF', '0') == '1'
    errors, summary, self_comparisons = aggregate(rows, engines, workloads)
    metadata = dict(cpu=os.environ['B_CPU'], os=os.environ['B_OS'], sha=os.environ['B_SHA'],
                    dirty=os.environ['B_DIRTY'] == 'true',
                    ounce_core=os.environ['B_OCV'], qemu_aarch64=os.environ['B_QEMUV'],
                    zig=os.environ['B_ZIGV'], cc=os.environ['B_CCV'])
    reference_kind = reference_engine(engines)
    # The shell computes REF_INDEPENDENT once; when it is passed, it is authoritative.
    ref_env = os.environ.get('B_REF_INDEPENDENT')
    reference_independent = (ref_env == '1') if ref_env is not None else reference_kind in ('native', 'qemu')
    doc = dict(schema='ounce-core/bench-vs-qemu-v1',
               host=dict(cpu=metadata['cpu'], os=metadata['os']),
               git=dict(sha=metadata['sha'], dirty=metadata['dirty']),
               tools=dict(ounce_core=metadata['ounce_core'], qemu_aarch64=metadata['qemu_aarch64'],
                          zig=metadata['zig'], cc=metadata['cc']),
               runs=int(os.environ['B_RUNS']), engines=engines, workloads=workloads,
               reference_kind=reference_kind,
               reference_independent=reference_kind in ('native', 'qemu'),
               self_comparison=bool(self_comparisons), self_comparisons=self_comparisons,
               self_comparison_allowed=allow_self,
               parity_ok=not errors and not self_comparisons, errors=errors,
               summary=summary, per_run=rows, metadata=metadata)
    with open(out + '/results.json', 'w') as f:
        f.write(json.dumps(doc, indent=2, sort_keys=True) + '\n')
    with open(out + '/RESULTS.md', 'w') as f:
        f.write(render_markdown(doc))
    for x in errors:
        print('PARITY FAILURE:', x, file=sys.stderr)
    if self_comparisons:
        suffix = ' (allowed by --allow-self-comparison)' if allow_self else ''
        print('SELF-COMPARISON: no native AArch64 or qemu-aarch64 available; the interpreter baseline is not an '
              f'independent reference for {", ".join(self_comparisons)}{suffix}.', file=sys.stderr)
    # A self-comparison is never green parity (parity_ok stays False above), but --allow-self-comparison lets the
    # script finish and write its labelled output with a zero exit. Without the flag, a self-comparison is an error.
    sys.exit(0 if not errors and (not self_comparisons or allow_self) else 1)


if __name__ == '__main__':
    main()
