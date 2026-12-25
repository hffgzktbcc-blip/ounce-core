import os
#!/usr/bin/env python3
"""Generate a random AArch64 test program: init registers, loop a random block N times, dump state."""
import random, sys, struct

seed = int(sys.argv[1]); out = sys.argv[2]
profile = sys.argv[3] if len(sys.argv) > 3 else "mix"
R = random.Random(seed)
GP = [f"x{i}" for i in range(0, 27)]          # x27 temp addr, x28 buffer, x29 counter, x30 lr
def x(): return R.choice(GP)
def w(): return "w" + x()[1:]
def v(): return f"v{R.randrange(32)}"
COND = "eq ne cs cc mi pl vs vc hi ls ge lt gt le al".split()
EDGE64 = [0, 1, 2, 0x7fffffffffffffff, 0x8000000000000000, 0xffffffffffffffff, 0x7fffffff, 0x80000000,
          0xffffffff, 0x100000000, 0x5555555555555555, 0xaaaaaaaaaaaaaaaa, 63, 64, 31, 32]
def rv64(): return R.choice(EDGE64) if R.random() < 0.4 else R.getrandbits(64)
FPS = [0.0, -0.0, 1.0, -1.0, 0.5, 3.0, float('inf'), float('-inf'), float('nan'), 1e-40, -1e-40,
       1e38, 3.4e38, 1.17549435e-38, 2.0**-149, 123.456]
def rf32():
    if R.random() < 0.15: return R.getrandbits(32)
    f = R.choice(FPS) if R.random() < 0.7 else R.uniform(-1e6, 1e6)
    b = struct.unpack('<I', struct.pack('<f', f))[0]
    if f != f and R.random() < 0.5: b = 0x7fa00001  # signalling NaN
    return b
def rf64():
    if R.random() < 0.15: return R.getrandbits(64)
    f = R.choice(FPS + [1e300, 2.0**-1074, 1e-310]) if R.random() < 0.7 else R.uniform(-1e9, 1e9)
    b = struct.unpack('<Q', struct.pack('<d', f))[0]
    if f != f and R.random() < 0.5: b = 0x7ff4000000000001
    return b
def rq():
    k = R.random()
    if k < 0.4: return [rf32() for _ in range(4)], 's'
    if k < 0.8: return [rf64() for _ in range(2)], 'd'
    return [R.getrandbits(64) for _ in range(2)], 'q'

def int_ins():
    k = R.randrange(40)
    sz = R.choice(["x", "w"])
    r = (lambda: x()) if sz == "x" else (lambda: w())
    bits = 64 if sz == "x" else 32
    if k == 0: return f"add {r()}, {r()}, #{R.randrange(4096)}"
    if k == 1: return f"subs {r()}, {r()}, #{R.randrange(4096)}"
    if k == 2: return f"adds {r()}, {r()}, {r()}, {R.choice(['lsl','lsr','asr'])} #{R.randrange(bits)}"
    if k == 3: return f"subs {r()}, {r()}, {r()}"
    if k == 4: return f"adcs {r()}, {r()}, {r()}"
    if k == 5: return f"sbcs {r()}, {r()}, {r()}"
    if k == 6: return f"{R.choice(['and','orr','eor','bic','orn','eon','ands','bics'])} {r()}, {r()}, {r()}, {R.choice(['lsl','lsr','asr','ror'])} #{R.randrange(bits)}"
    if k == 7: return f"{R.choice(['lslv','lsrv','asrv','rorv'])} {r()}, {r()}, {r()}"
    if k == 8: return f"{R.choice(['mul','udiv','sdiv'])} {r()}, {r()}, {r()}"
    if k == 9: return f"{R.choice(['madd','msub'])} {r()}, {r()}, {r()}, {r()}"
    if k == 10: return f"{R.choice(['smulh','umulh'])} {x()}, {x()}, {x()}"
    if k == 11: return f"{R.choice(['smaddl','umaddl','smsubl','umsubl'])} {x()}, {w()}, {w()}, {x()}"
    if k == 12: return f"{R.choice(['csel','csinc','csinv','csneg'])} {r()}, {r()}, {r()}, {R.choice(COND)}"
    if k == 13: return f"{R.choice(['ccmp','ccmn'])} {r()}, {r()}, #{R.randrange(16)}, {R.choice(COND)}"
    if k == 14: return f"{R.choice(['ccmp','ccmn'])} {r()}, #{R.randrange(32)}, #{R.randrange(16)}, {R.choice(COND)}"
    if k == 15:
        lsb = R.randrange(bits); wid = R.randrange(1, bits - lsb + 1)
        return f"{R.choice(['ubfx','sbfx','bfxil'])} {r()}, {r()}, #{lsb}, #{wid}"
    if k == 16:
        lsb = R.randrange(bits); wid = R.randrange(1, bits - lsb + 1)
        return f"{R.choice(['bfi','ubfiz','sbfiz'])} {r()}, {r()}, #{lsb}, #{wid}"
    if k == 17: return f"extr {r()}, {r()}, {r()}, #{R.randrange(bits)}"
    if k == 18: return f"{R.choice(['clz','cls','rbit','rev','rev16'])} {r()}, {r()}"
    if k == 19: return f"rev32 {x()}, {x()}"
    if k == 20: return f"{R.choice(['sxtb','sxth','uxtb','uxth'])} {w()}, {w()}"
    if k == 21: return f"sxtw {x()}, {w()}"
    if k == 22: return f"add {x()}, {x()}, {w()}, {R.choice(['uxtb','uxth','uxtw','sxtb','sxth','sxtw'])} #{R.randrange(5)}"
    if k == 23: return f"subs {x()}, {x()}, {w()}, {R.choice(['uxtw','sxtw','sxtb'])} #{R.randrange(5)}"
    if k == 24: return f"{R.choice(['movz','movk','movn'])} {x()}, #{R.randrange(65536)}, lsl #{R.choice([0,16,32,48])}"
    if k == 25: return f"{R.choice(['cset','csetm'])} {r()}, {R.choice(COND[:-1])}"
    if k == 26: return f"neg{R.choice(['','s'])} {r()}, {r()}"
    if k == 27: return f"tst {r()}, {r()}"
    if k == 28: return f"cmp {r()}, #{R.randrange(4096)}"
    if k == 29: return f"cmn {r()}, {r()}"
    if k == 30: return f"{R.choice(['and','orr','eor','ands'])} x{R.randrange(27)}, x{R.randrange(27)}, #{R.choice(['0xff','0xffff0000','0x5555555555555555','0x1','0xfffffffffffffffe','0x3c'])}"
    if k == 31: return f"abs {r()}, {r()}" if False else f"mvn {r()}, {r()}"
    if k == 32: return f"crc32{R.choice(['b','h','w','cb','ch','cw'])} {w()}, {w()}, {w()}"
    if k == 33: return f"crc32{R.choice(['x','cx'])} {w()}, {w()}, {x()}"
    return mem_ins()

def mem_ins():
    k = R.randrange(14)
    if k == 0:
        sz, a = R.choice([("x", 8), ("w", 4)]); off = R.randrange(0, 2048 // a) * a
        return f"{R.choice(['ldr','str'])} {sz}{R.randrange(27)}, [x28, #{off}]"
    if k == 1:
        op = R.choice(['ldrb','strb','ldrh','strh','ldrsb','ldrsh','ldrsw'])
        a = {'ldrb':1,'strb':1,'ldrh':2,'strh':2,'ldrsb':1,'ldrsh':2,'ldrsw':4}[op]
        reg = ('w' if op in ('ldrb','strb','ldrh','strh') else R.choice(['w','x'])) if op != 'ldrsw' else 'x'
        return f"{op} {reg}{R.randrange(27)}, [x28, #{R.randrange(0, 2048 // a) * a}]"
    if k == 2:
        a = R.randrange(27); b = R.randrange(27)
        while b == a: b = R.randrange(27)
        return f"{R.choice(['ldp','stp'])} x{a}, x{b}, [x28, #{R.randrange(0, 63) * 8}]"
    if k == 3: return f"ldur x{R.randrange(27)}, [x28, #{R.randrange(1, 250)}]"
    if k == 4: return f"stur w{R.randrange(27)}, [x28, #{R.randrange(1, 250)}]"
    if k in (5, 6, 7):
        sz, a = R.choice([("x", 8), ("w", 4), ("b", 1), ("h", 2)])
        off = R.randrange(0, 2048 // 8) * 8
        regs = ("x" if sz == "x" else "w")
        op = R.choice(['ldadd','ldclr','ldeor','ldset','swp'] + (['ldsmax','ldsmin','ldumax','ldumin'] if os.environ.get('GEN_FULL_LSE') else []))
        sfx = R.choice(['', 'a', 'l', 'al'])
        name = op + sfx + ({'b': 'b', 'h': 'h'}.get(sz, ''))
        return f"add x27, x28, #{off}\n  {name} {regs}{R.randrange(27)}, {regs}{R.randrange(27)}, [x27]"
    if k == 8:
        off = R.randrange(0, 2048 // 8) * 8
        return f"add x27, x28, #{off}\n  {R.choice(['ldar','stlr','ldapr'])} x{R.randrange(27)}, [x27]"
    if k == 9:
        off = R.randrange(0, 2048 // 8) * 8
        return f"add x27, x28, #{off}\n  cas{R.choice(['','a','l','al'])} x{R.randrange(27)}, x{R.randrange(27)}, [x27]"
    if k == 10:
        return f"{R.choice(['ldr','str'])} q{R.randrange(32)}, [x28, #{R.randrange(0, 2048 // 16) * 16}]"
    if k == 11:
        a = R.randrange(32); b = R.randrange(32)
        while b == a: b = R.randrange(32)
        return f"{R.choice(['ldp','stp'])} q{a}, q{b}, [x28, #{R.randrange(0, 60) * 16}]"
    if k == 12:
        off = R.randrange(0, 2048 // 16) * 16
        return f"add x27, x28, #{off}\n  ld1r {{{v()}.{R.choice(['16b','8h','4s','2d','2s','8b','4h','1d'])}}}, [x27]"
    return f"ldr {R.choice(['s','d','h','b'])}{R.randrange(32)}, [x28, #{R.randrange(0, 128) * 16}]"

def fp_ins():
    k = R.randrange(26)
    t = R.choice(['s', 'd'])
    f = lambda: f"{t}{R.randrange(32)}"
    if k == 0: return f"{R.choice(['fadd','fsub','fmul','fdiv','fmax','fmin','fmaxnm','fminnm','fnmul','fabd'])} {f()}, {f()}, {f()}"
    if k == 1: return f"{R.choice(['fmadd','fmsub','fnmadd','fnmsub'])} {f()}, {f()}, {f()}, {f()}"
    if k == 2: return f"{R.choice(['fsqrt','fabs','fneg','frintn','frintz','frintm','frintp','frinta','frintx','frinti'])} {f()}, {f()}"
    if k == 3: return f"{R.choice(['fcmp','fcmpe'])} {f()}, {f()}"
    if k == 4: return f"fcsel {f()}, {f()}, {f()}, {R.choice(COND)}"
    if k == 5: return f"{R.choice(['fcvtzs','fcvtzu','fcvtns','fcvtas','fcvtms','fcvtps'])} {R.choice(['x','w'])}{R.randrange(27)}, {f()}"
    if k == 6: return f"{R.choice(['scvtf','ucvtf'])} {f()}, {R.choice(['x','w'])}{R.randrange(27)}"
    if k == 7: return f"fcvt {'d' if t=='s' else 's'}{R.randrange(32)}, {f()}"
    if k == 8: return f"fmov {R.choice(['x','w'])[0] if False else ('x' if t=='d' else 'w')}{R.randrange(27)}, {f()}"
    if k == 9: return f"fmov {f()}, {('x' if t=='d' else 'w')}{R.randrange(27)}"
    vt = R.choice(['4s', '2s', '2d'])
    vv = lambda: f"{v()}.{vt}"
    if k in (10, 11, 12): return f"{R.choice(['fadd','fsub','fmul','fdiv'])} {vv()}, {vv()}, {vv()}"
    if k in (13, 14): return f"{R.choice(['fmla','fmls'])} {vv()}, {vv()}, {vv()}"
    if k in (15, 16):
        el = 's' if vt in ('4s', '2s') else 'd'; idx = R.randrange(4 if el == 's' else 2)
        return f"{R.choice(['fmul','fmla','fmls'])} {vv()}, {vv()}, v{R.randrange(16)}.{el}[{idx}]"
    if k == 17:
        el = R.choice(['s', 'd']); idx = R.randrange(4 if el == 's' else 2)
        return f"{R.choice(['fmul','fmla','fmls'])} {el}{R.randrange(32)}, {el}{R.randrange(32)}, v{R.randrange(16)}.{el}[{idx}]"
    if k == 18:
        b = R.choice(['8b', '16b']); return f"ext {v()}.{b}, {v()}.{b}, {v()}.{b}, #{R.randrange(8 if b=='8b' else 16)}"
    if k == 19: return f"{R.choice(['add','sub','mul','cmeq','cmgt','cmhi','smax','umin'])} {v()}.{R.choice(['4s','8h','16b'])}, {v()}.4s, {v()}.4s".replace(', v', ', v') if False else (lambda tt: f"{R.choice(['add','sub','mul','cmeq','cmgt','cmhi','smax','umin'])} {v()}.{tt}, {v()}.{tt}, {v()}.{tt}")(R.choice(['4s','8h','16b']))
    if k == 20: return f"{R.choice(['and','orr','eor','bic'])} {v()}.16b, {v()}.16b, {v()}.16b"
    if k == 21: return f"{R.choice(['fmaxnm','fminnm','fmax','fmin','fabd','faddp','fmulx','frecps','frsqrts'])} {vv()}, {vv()}, {vv()}"
    if k == 22: return f"{R.choice(['fabs','fneg','fsqrt','frintn','frecpe','frsqrte','fcvtzs','scvtf'])} {vv()}, {vv()}"
    if k == 23: return f"{R.choice(['fcmeq','fcmge','fcmgt'])} {vv()}, {vv()}, {vv()}"
    if k == 24: return f"dup {v()}.4s, w{R.randrange(27)}"
    return f"mov {v()}.16b, {v()}.16b"


def adv_ins():
    k = R.randrange(22)
    if k == 0: return f"{R.choice(['eor3','bcax'])} {v()}.16b, {v()}.16b, {v()}.16b, {v()}.16b"
    if k == 1: return f"rax1 {v()}.2d, {v()}.2d, {v()}.2d"
    if k == 2: return f"xar {v()}.2d, {v()}.2d, {v()}.2d, #{R.randrange(64)}"
    if k == 3: return f"{R.choice(['sha512h','sha512h2'])} q{R.randrange(32)}, q{R.randrange(32)}, {v()}.2d"
    if k == 4: return f"{R.choice(['sha512su0'])} {v()}.2d, {v()}.2d"
    if k == 5: return f"sha512su1 {v()}.2d, {v()}.2d, {v()}.2d"
    if k == 6: return f"sm3ss1 {v()}.4s, {v()}.4s, {v()}.4s, {v()}.4s"
    if k == 7: return f"{R.choice(['sm3tt1a','sm3tt1b','sm3tt2a','sm3tt2b'])} {v()}.4s, {v()}.4s, {v()}.s[{R.randrange(4)}]"
    if k == 8: return f"{R.choice(['sm3partw1','sm3partw2','sm4ekey'])} {v()}.4s, {v()}.4s, {v()}.4s"
    if k == 9: return f"sm4e {v()}.4s, {v()}.4s"
    if k == 10: return f"{R.choice(['fmlal','fmlsl','fmlal2','fmlsl2'])} {v()}.4s, {v()}.4h, {v()}.4h"
    if k == 11: return f"{R.choice(['fmlal','fmlsl','fmlal2','fmlsl2'])} {v()}.4s, {v()}.4h, v{R.randrange(16)}.h[{R.randrange(8)}]"
    if k == 12: return f"{R.choice(['sqrdmlah','sqrdmlsh','sqrdmulh'])} {v()}.{R.choice(['4s','8h'])}, ".replace(', ', '') if False else (lambda t: f"{R.choice(['sqrdmlah','sqrdmlsh'])} {v()}.{t}, {v()}.{t}, {v()}.{t}")(R.choice(['4s','8h']))
    if k == 13: return (lambda t: f"fcadd {v()}.{t}, {v()}.{t}, {v()}.{t}, #{R.choice([90,270])}")(R.choice(['4s','2d','8h']))
    if k == 14: return (lambda t: f"fcmla {v()}.{t}, {v()}.{t}, {v()}.{t}, #{R.choice([0,90,180,270])}")(R.choice(['4s','2d','8h']))
    if k == 15: return f"{R.choice(['aese','aesd'])} {v()}.16b, {v()}.16b" if R.random()<0.5 else f"{R.choice(['aesmc','aesimc'])} {v()}.16b, {v()}.16b"
    if k == 16: return (lambda t: f"pmull{'' if t=='8b' else '2'} {v()}.8h, {v()}.{t}, {v()}.{t}")(R.choice(['8b','16b']))
    if k == 17: return f"{R.choice(['cfinv','axflag','xaflag'])}"
    if k == 18: return f"rmif x{R.randrange(27)}, #{R.randrange(64)}, #{R.randrange(16)}"
    if k == 19: return f"{R.choice(['setf8','setf16'])} w{R.randrange(27)}"
    if k == 20: return f"{R.choice(['fadd','fsub','fmul','fdiv','fmax','fminnm'])} h{R.randrange(32)}, h{R.randrange(32)}, h{R.randrange(32)}"
    return f"{R.choice(['sha1c','sha1p','sha1m'])} q{R.randrange(32)}, s{R.randrange(32)}, {v()}.4s" if R.random()<0.5 else f"{R.choice(['sha256h','sha256h2'])} q{R.randrange(32)}, q{R.randrange(32)}, {v()}.4s"


LBL = [0]
def br_block():
    out = []
    for _ in range(R.randrange(1, 4)):
        LBL[0] += 1; lab = f"L{LBL[0]}"
        k = R.randrange(5)
        if k == 0: head = f"b.{R.choice(COND[:-1])} {lab}"
        elif k == 1: head = f"{R.choice(['cbz','cbnz'])} {x()}, {lab}"
        elif k == 2: head = f"{R.choice(['tbz','tbnz'])} {x()}, #{R.randrange(64)}, {lab}"
        elif k == 3: head = f"{R.choice(['cbz','cbnz'])} {w()}, {lab}"
        else:
            LBL[0] += 1; ex = f"L{LBL[0]}"
            # exclusive pair at a buffer slot with one retry-free attempt
            off = R.randrange(0, 2048 // 8) * 8
            st = R.randrange(27); dt = R.choice([r for r in range(27) if r != st])
            return [f"add x27, x28, #{off}", f"ldxr x{R.randrange(27)}, [x27]", f"stxr w{st}, x{dt}, [x27]"]
        out.append(head)
        out += [int_ins() if R.random() < 0.6 else (fp_ins() if R.random() < 0.5 else mem_ins()) for _ in range(R.randrange(1, 4))]
        out.append(f"{lab}:")
    return out

def ins():
    if profile == "int": return int_ins()
    if profile == "fp": return fp_ins()
    if profile == "mem": return mem_ins()
    if profile == "adv": return adv_ins() if R.random() < 0.7 else fp_ins()
    k = R.random()
    return int_ins() if k < 0.45 else (fp_ins() if k < 0.8 else mem_ins())

N = R.choice([1, 3, 80, 200])
body = []
for _ in range(R.randrange(4, 40)):
    if profile == "br" and R.random() < 0.35:
        body += [l.replace("\n  ", "\n") for l in br_block()]
    else:
        body.append(ins())
fpcr = 0
if R.random() < 0.25:
    fpcr = R.choice([1 << 24, 1 << 25, 3 << 22, 1 << 22, 2 << 22, (1 << 24) | (1 << 25)])
L = []
L.append(".text\n.global _start\n_start:")
L.append("  adrp x28, buf\n  add x28, x28, :lo12:buf")
L.append("  adrp x27, init\n  add x27, x27, :lo12:init")
for i in range(0, 27, 1):
    L.append(f"  ldr x{i}, [x27, #{i*8}]")
for i in range(0, 32, 2):
    L.append(f"  ldp q{i}, q{i+1}, [x27, #{27*8 + 8 + i*16}]")
L.append(f"  ldr x27, [x27, #{27*8}]\n  msr nzcv, x27")
L.append(f"  movz x27, #{fpcr >> 16}, lsl #16\n  msr fpcr, x27\n  msr fpsr, xzr")
L.append(f"  mov w29, #{N}")
L.append("loop:")
L += ["  " + b for b in body]
L.append("  sub w29, w29, #1\n  cbnz w29, loop")
L.append("  adrp x29, outbuf\n  add x29, x29, :lo12:outbuf")
for i in range(0, 27):
    L.append(f"  str x{i}, [x29, #{i*8}]")
for i in range(0, 32, 2):
    L.append(f"  stp q{i}, q{i+1}, [x29, #{27*8 + 24 + i*16}]")
L.append("  mrs x0, nzcv\n  str x0, [x29, #216]\n  mrs x0, fpsr\n  str x0, [x29, #224]")
L.append("  mov x0, #1\n  mov x1, x29\n  mov x2, #752\n  mov x8, #64\n  svc #0")
L.append("  mov x0, #1\n  mov x1, x28\n  mov x2, #2048\n  mov x8, #64\n  svc #0")
L.append("  mov x0, #0\n  mov x8, #93\n  svc #0")
L.append(".data\n.balign 16\ninit:")
vals = [rv64() for _ in range(27)]
L += [f"  .quad {hex(q)}" for q in vals]
L.append(f"  .quad {hex(R.randrange(16) << 28)}")
for i in range(32):
    lanes, kind = rq()
    if kind == 's': L.append("  .word " + ", ".join(hex(a) for a in lanes))
    else: L.append("  .quad " + ", ".join(hex(a) for a in lanes))
L.append(".balign 16\nbuf:")
L += ["  .quad " + ", ".join(hex(R.getrandbits(64)) for _ in range(4)) for _ in range(64)]
L.append(".bss\n.balign 16\noutbuf: .space 768")
open(out, "w").write("\n".join(L) + "\n")
