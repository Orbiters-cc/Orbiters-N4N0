"""Thread stacks of a live process, by name: each thread suspended for a moment, walked with DbgHelp's StackWalk64,
symbolised from the PDBs beside its modules, then resumed. No dump is written (RULES: no memory dump kept).

    python stacks.py <pid> [--sym <dir>] [--depth 40]

Batch 1213: the sandbox overlay that stops drawing and logging while alive at low CPU; which thread waits on what."""
import argparse
import ctypes as C
import ctypes.wintypes as W
import sys

k32 = C.WinDLL('kernel32', use_last_error=True)
dbg = C.WinDLL('dbghelp', use_last_error=True)

PROCESS_ALL = 0x0010 | 0x0400 | 0x0008 | 0x0020  # VM_READ | QUERY_INFORMATION | VM_OPERATION | VM_WRITE (read only used)
THREAD_ACCESS = 0x0002 | 0x0008 | 0x0010 | 0x0040  # SUSPEND_RESUME | GET_CONTEXT | SET_CONTEXT(not used) | QUERY_INFORMATION
TH32CS_SNAPTHREAD = 0x4
CONTEXT_FULL = 0x10000B
IMAGE_FILE_MACHINE_AMD64 = 0x8664


class THREADENTRY32(C.Structure):
    _fields_ = [('dwSize', W.DWORD), ('cntUsage', W.DWORD), ('th32ThreadID', W.DWORD), ('th32OwnerProcessID', W.DWORD),
                ('tpBasePri', W.LONG), ('tpDeltaPri', W.LONG), ('dwFlags', W.DWORD)]


class M128A(C.Structure):
    _fields_ = [('Low', C.c_uint64), ('High', C.c_int64)]


class CONTEXT(C.Structure):
    _pack_ = 16
    _fields_ = ([(n, C.c_uint64) for n in ('P1Home', 'P2Home', 'P3Home', 'P4Home', 'P5Home', 'P6Home')]
                + [('ContextFlags', W.DWORD), ('MxCsr', W.DWORD)]
                + [(n, W.WORD) for n in ('SegCs', 'SegDs', 'SegEs', 'SegFs', 'SegGs', 'SegSs')] + [('EFlags', W.DWORD)]
                + [(n, C.c_uint64) for n in ('Dr0', 'Dr1', 'Dr2', 'Dr3', 'Dr6', 'Dr7', 'Rax', 'Rcx', 'Rdx', 'Rbx', 'Rsp', 'Rbp',
                                             'Rsi', 'Rdi', 'R8', 'R9', 'R10', 'R11', 'R12', 'R13', 'R14', 'R15', 'Rip')]
                + [('FltSave', C.c_byte * 512), ('VectorRegister', M128A * 26), ('VectorControl', C.c_uint64)]
                + [(n, C.c_uint64) for n in ('DebugControl', 'LastBranchToRip', 'LastBranchFromRip', 'LastExceptionToRip',
                                             'LastExceptionFromRip')])


class ADDRESS64(C.Structure):
    _fields_ = [('Offset', C.c_uint64), ('Segment', W.WORD), ('Mode', C.c_int)]


class KDHELP64(C.Structure):
    _fields_ = [('data', C.c_uint64 * 20)]


class STACKFRAME64(C.Structure):
    _fields_ = [('AddrPC', ADDRESS64), ('AddrReturn', ADDRESS64), ('AddrFrame', ADDRESS64), ('AddrStack', ADDRESS64),
                ('FuncTableEntry', C.c_void_p), ('Params', C.c_uint64 * 4), ('Far', W.BOOL), ('Virtual', W.BOOL),
                ('Reserved', C.c_uint64 * 3), ('KdHelp', KDHELP64), ('AddrBStore', ADDRESS64)]


class SYMBOL_INFOW(C.Structure):
    _fields_ = [('SizeOfStruct', W.ULONG), ('TypeIndex', W.ULONG), ('Reserved', C.c_uint64 * 2), ('Index', W.ULONG),
                ('Size', W.ULONG), ('ModBase', C.c_uint64), ('Flags', W.ULONG), ('Value', C.c_uint64), ('Address', C.c_uint64),
                ('Register', W.ULONG), ('Scope', W.ULONG), ('Tag', W.ULONG), ('NameLen', W.ULONG), ('MaxNameLen', W.ULONG),
                ('Name', C.c_wchar * 1024)]


class IMAGEHLP_MODULEW64(C.Structure):
    _fields_ = [('SizeOfStruct', W.DWORD), ('BaseOfImage', C.c_uint64), ('ImageSize', W.DWORD), ('TimeDateStamp', W.DWORD),
                ('CheckSum', W.DWORD), ('NumSyms', W.DWORD), ('SymType', C.c_int), ('ModuleName', C.c_wchar * 32),
                ('ImageName', C.c_wchar * 256), ('LoadedImageName', C.c_wchar * 256), ('LoadedPdbName', C.c_wchar * 256),
                ('CVSig', W.DWORD), ('CVData', C.c_wchar * 780), ('PdbSig', W.DWORD), ('PdbSig70', C.c_byte * 16),
                ('PdbAge', W.DWORD), ('PdbUnmatched', W.BOOL), ('DbgUnmatched', W.BOOL), ('LineNumbers', W.BOOL),
                ('GlobalSymbols', W.BOOL), ('TypeInfo', W.BOOL), ('SourceIndexed', W.BOOL), ('Publics', W.BOOL),
                ('MachineType', W.DWORD), ('Reserved', W.DWORD)]


k32.OpenProcess.restype = W.HANDLE
k32.OpenThread.restype = W.HANDLE
k32.CreateToolhelp32Snapshot.restype = W.HANDLE
dbg.SymFunctionTableAccess64.restype = C.c_void_p
dbg.SymFunctionTableAccess64.argtypes = [W.HANDLE, C.c_uint64]
dbg.SymGetModuleBase64.restype = C.c_uint64
dbg.SymGetModuleBase64.argtypes = [W.HANDLE, C.c_uint64]
dbg.StackWalk64.argtypes = [W.DWORD, W.HANDLE, W.HANDLE, C.POINTER(STACKFRAME64), C.c_void_p, C.c_void_p, C.c_void_p, C.c_void_p, C.c_void_p]
dbg.SymInitializeW.argtypes = [W.HANDLE, W.LPCWSTR, W.BOOL]
dbg.SymFromAddrW.argtypes = [W.HANDLE, C.c_uint64, C.POINTER(C.c_uint64), C.POINTER(SYMBOL_INFOW)]
dbg.SymGetModuleInfoW64.argtypes = [W.HANDLE, C.c_uint64, C.POINTER(IMAGEHLP_MODULEW64)]
k32.GetThreadDescription.argtypes = [W.HANDLE, C.POINTER(W.LPWSTR)]

FTA = C.WINFUNCTYPE(C.c_void_p, W.HANDLE, C.c_uint64)(lambda h, a: dbg.SymFunctionTableAccess64(h, a))
GMB = C.WINFUNCTYPE(C.c_uint64, W.HANDLE, C.c_uint64)(lambda h, a: dbg.SymGetModuleBase64(h, a))


def threads(pid):
    snap = k32.CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)
    e = THREADENTRY32(); e.dwSize = C.sizeof(e)
    out = []
    ok = k32.Thread32First(snap, C.byref(e))
    while ok:
        if e.th32OwnerProcessID == pid:
            out.append(e.th32ThreadID)
        ok = k32.Thread32Next(snap, C.byref(e))
    k32.CloseHandle(snap)
    return out


def name_of(proc, addr):
    sym = SYMBOL_INFOW(); sym.SizeOfStruct = 88; sym.MaxNameLen = 1024
    disp = C.c_uint64()
    mod = IMAGEHLP_MODULEW64(); mod.SizeOfStruct = C.sizeof(mod)
    m = mod.ModuleName if dbg.SymGetModuleInfoW64(proc, addr, C.byref(mod)) else '?'
    if dbg.SymFromAddrW(proc, addr, C.byref(disp), C.byref(sym)):
        return f'{m}!{sym.Name}+0x{disp.value:x}'
    return f'{m}+0x{addr - mod.BaseOfImage:x}' if m != '?' else f'0x{addr:x}'


def walk(proc, tid, depth):
    th = k32.OpenThread(THREAD_ACCESS, False, tid)
    if not th:
        return None, [f'(cannot open thread: {C.get_last_error()})']
    desc = W.LPWSTR()
    title = desc.value if k32.GetThreadDescription(th, C.byref(desc)) == 0 and desc.value else ''
    frames = []
    if k32.SuspendThread(th) == 0xFFFFFFFF:
        k32.CloseHandle(th); return title, ['(cannot suspend)']
    try:
        ctx = CONTEXT(); ctx.ContextFlags = CONTEXT_FULL
        if not k32.GetThreadContext(th, C.byref(ctx)):
            return title, [f'(no context: {C.get_last_error()})']
        sf = STACKFRAME64()
        sf.AddrPC.Offset, sf.AddrPC.Mode = ctx.Rip, 3
        sf.AddrFrame.Offset, sf.AddrFrame.Mode = ctx.Rbp, 3
        sf.AddrStack.Offset, sf.AddrStack.Mode = ctx.Rsp, 3
        for _ in range(depth):
            if not dbg.StackWalk64(IMAGE_FILE_MACHINE_AMD64, proc, th, C.byref(sf), C.byref(ctx), None, FTA, GMB, None):
                break
            if not sf.AddrPC.Offset:
                break
            frames.append(name_of(proc, sf.AddrPC.Offset))
    finally:
        k32.ResumeThread(th); k32.CloseHandle(th)
    return title, frames


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('pid', type=int)
    ap.add_argument('--sym', default=None, help='extra symbol folder (the release PDB)')
    ap.add_argument('--depth', type=int, default=40)
    a = ap.parse_args()
    proc = k32.OpenProcess(PROCESS_ALL, False, a.pid)
    if not proc:
        sys.exit(f'cannot open {a.pid}: {C.get_last_error()}')
    dbg.SymSetOptions(0x2 | 0x4 | 0x10 | 0x200)  # UNDNAME | DEFERRED_LOADS | LOAD_LINES | FAIL_CRITICAL_ERRORS
    if not dbg.SymInitializeW(proc, a.sym, True):
        sys.exit(f'SymInitialize: {C.get_last_error()}')
    try:
        for tid in threads(a.pid):
            title, frames = walk(proc, tid, a.depth)
            print(f'--- thread {tid} {title or ""}')
            for f in frames:
                print('   ', f)
    finally:
        dbg.SymCleanup(proc); k32.CloseHandle(proc)


if __name__ == '__main__':
    main()
