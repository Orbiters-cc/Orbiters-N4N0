"""Stack frame sizes of every function in a Windows x64 exe, from its PDB (DbgHelp) and each prologue's `sub rsp`.
Usage: python frames.py <exe> [top] [name-filter-regex]. Prints the largest frames (bytes, name)."""
import ctypes, ctypes.wintypes as W, re, struct, sys

exe = sys.argv[1]
top = int(sys.argv[2]) if len(sys.argv) > 2 else 60
flt = re.compile(sys.argv[3]) if len(sys.argv) > 3 else None
data = open(exe, 'rb').read()
pe = struct.unpack_from('<I', data, 0x3C)[0]
nsec = struct.unpack_from('<H', data, pe + 6)[0]
optsz = struct.unpack_from('<H', data, pe + 20)[0]
base = struct.unpack_from('<Q', data, pe + 24 + 24)[0]
secs = []
for i in range(nsec):
    o = pe + 24 + optsz + 40 * i
    vsz, va, rsz, rptr = struct.unpack_from('<IIII', data, o + 8)
    secs.append((va, max(vsz, rsz), rptr))

def at(rva, n):
    for va, sz, ptr in secs:
        if va <= rva < va + sz:
            return data[ptr + rva - va: ptr + rva - va + n]
    return b''

def frame(code):
    """Bytes reserved by the prologue (pushes + sub rsp)."""
    i = 0; pushes = 0; n = len(code)
    while i < n and i < 48:
        b = code[i]
        if 0x50 <= b <= 0x57: pushes += 8; i += 1; continue
        if b == 0x41 and i + 1 < n and 0x50 <= code[i + 1] <= 0x57: pushes += 8; i += 2; continue
        if code[i:i + 3] == b'\x48\x81\xec': return pushes + struct.unpack_from('<I', code, i + 3)[0]
        if code[i:i + 3] == b'\x48\x83\xec': return pushes + code[i + 3]
        if b == 0xB8 and code[i + 5:i + 6] == b'\xe8':   # mov eax, N; call __chkstk; sub rsp, rax
            return pushes + struct.unpack_from('<I', code, i + 1)[0]
        if code[i:i + 3] in (b'\x48\x89\x4c', b'\x48\x89\x54', b'\x4c\x89\x44', b'\x4c\x89\x4c', b'\x48\x89\x5c', b'\x48\x89\x6c', b'\x48\x89\x74', b'\x48\x89\x7c'):
            i += 5; continue   # home-space spills: mov [rsp+x], reg
        if code[i:i + 2] in (b'\x48\x8d',): i += 5; continue
        return pushes
    return pushes

dbg = ctypes.WinDLL('dbghelp')
proc = W.HANDLE(0x1234)
dbg.SymSetOptions(0x2 | 0x4)  # undname, deferred loads
dbg.SymInitializeW(proc, None, False)
dbg.SymLoadModuleExW.restype = ctypes.c_uint64
mod = dbg.SymLoadModuleExW(proc, None, ctypes.c_wchar_p(exe), None, ctypes.c_uint64(base), ctypes.c_uint32(len(data)), None, 0)

class SYM(ctypes.Structure):
    _fields_ = [('SizeOfStruct', W.ULONG), ('TypeIndex', W.ULONG), ('Reserved', ctypes.c_uint64 * 2), ('Index', W.ULONG),
                ('Size', W.ULONG), ('ModBase', ctypes.c_uint64), ('Flags', W.ULONG), ('Value', ctypes.c_uint64),
                ('Address', ctypes.c_uint64), ('Register', W.ULONG), ('Scope', W.ULONG), ('Tag', W.ULONG),
                ('NameLen', W.ULONG), ('MaxNameLen', W.ULONG), ('Name', ctypes.c_wchar * 1)]
found = {}
CB = ctypes.WINFUNCTYPE(W.BOOL, ctypes.POINTER(SYM), W.ULONG, ctypes.c_void_p)
def cb(p, size, ctx):
    s = p.contents
    if s.Tag in (5, 10):  # Function, PublicSymbol
        name = ctypes.wstring_at(ctypes.addressof(s) + SYM.Name.offset, s.NameLen)
        found[s.Address] = name
    return True
dbg.SymEnumSymbolsW(proc, ctypes.c_uint64(mod), ctypes.c_wchar_p('*'), CB(cb), None)
rows = []
for addr, name in found.items():
    if flt and not flt.search(name): continue
    f = frame(at(addr - base, 64))
    rows.append((f, name))
rows.sort(reverse=True)
print(len(found), 'symbols')
for f, name in rows[:top]:
    print(f'{f:>8} {name[:200]}')
