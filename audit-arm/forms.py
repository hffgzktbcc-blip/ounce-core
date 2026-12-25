import subprocess, struct, sys, os
B = sys.argv[1]; tmpl = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'qtmpl.S')).read()
forms = ["str q0, [x22]", "stur q0, [x22]", "str q0, [x22, #0]!", "str q0, [x22], #16", "str q0, [x22, xzr]",
 "stp d0, d1, [x22]", "stp d0, d1, [x22, #0]!", "stp d0, d1, [x22], #16", "stnp d0, d1, [x22]",
 "stp x0, x1, [x22]", "stp x0, x1, [x22, #0]!", "stp x0, x1, [x22], #16", "stnp x0, x1, [x22]",
 "stp w0, w1, [x22, #4]", "stp w0, w1, [x22, #4]!", "stp s0, s1, [x22, #4]", "stp q0, q1, [x27]", "stnp q0, q1, [x27]", "stp q0, q1, [x27, #0]!",
 "st1 {v0.16b}, [x22]", "st1 {v0.16b, v1.16b}, [x27]", "st1 {v0.16b, v1.16b}, [x27], #32", "st2 {v0.8b, v1.8b}, [x22]",
 "st2 {v0.16b, v1.16b}, [x27]", "st3 {v0.8b, v1.8b, v2.8b}, [x22]", "st4 {v0.8b, v1.8b, v2.8b, v3.8b}, [x27]",
 "st1 {v0.2d, v1.2d, v2.2d, v3.2d}, [x27]", "str x0, [x22, #4]", "sturh w0, [x22, #7]", "stur w0, [x22, #6]", "str d0, [x22, #4]"]
engines = sys.argv[2].split(',')
for f in forms:
    t = tmpl.replace("22*8]", "27*8]") if "x27" in f else tmpl
    open('/tmp/qf.S','w').write(t.replace("  str q0, [x22]\n", "  " + f + "\n", 1))
    r = subprocess.run(["clang","--target=aarch64-linux-gnu","-march=armv8.6-a","-nostdlib","-static","-fuse-ld=lld","-Wl,-Ttext=0x400000","/tmp/qf.S","-o","/tmp/qf.elf"],capture_output=True,text=True)
    if r.returncode: print(f"{f:38s} ASM FAIL {r.stderr[:120]}"); continue
    row=[]
    for e in engines:
        p = subprocess.run(["/tmp/qf.elf"] if e == "chip" else [B,"run-elf","/tmp/qf.elf",f"--cpu={e}"],capture_output=True)
        d=p.stdout
        if len(d)==48:
            w=struct.unpack("<6Q",d); base = w[5]
            exp_base = None
            row.append(f"{e}:{'WROTE' if w[0] else 'none'}{'' if w[0]==0 else '(%x)'%w[0]} base={'%x'%(base&0xfff)}")
        else: row.append(f"{e}:rc{p.returncode}/{len(d)}B")
    print(f"{f:38s} " + "  ".join(row), flush=True)
