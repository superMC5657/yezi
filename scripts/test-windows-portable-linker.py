"""Cross-link ordinary GUI/console PE fixtures; never execute them on Linux."""
import argparse
import ctypes as C
import ctypes.util
import os
from pathlib import Path
import subprocess
import tempfile

def build(root, edition=0):
    root.mkdir(exist_ok=True)
    lib = C.CDLL(ctypes.util.find_library("LLVM-19") or ctypes.util.find_library("LLVM-17"))
    p, s, i = C.c_void_p, C.c_char_p, C.c_int
    def fn(name, result, *args):
        f = getattr(lib, name)
        f.argtypes, f.restype = args, result
        return f
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    linker = next(sysroot.glob("lib/rustlib/*/bin/rust-lld"))
    for family, triple, machine in [("X86", "i686", "x86"), ("X86", "x86_64", "x64"), ("AArch64", "aarch64", "arm64")]:
        out = root / machine
        out.mkdir(exist_ok=True)
        for part in ["TargetInfo", "Target", "TargetMC", "AsmPrinter"]:
            fn("LLVMInitialize" + family + part, None)()
        target = p()
        err = s()
        triple = (triple + "-pc-windows-msvc").encode()
        assert not fn("LLVMGetTargetFromTriple", i, s, C.POINTER(p), C.POINTER(s))(triple, C.byref(target), C.byref(err)), err.value
        tm = fn("LLVMCreateTargetMachine", p, p, s, s, s, i, i, i)(target, triple, b"generic", b"", 2, 0, 0)
        for name, source in [
            ("leaf", "define dllexport i32 @leaf() { ret i32 0 }"),
            ("middle", "declare dllimport i32 @leaf()\ndefine dllexport i32 @middle() { %r = call i32 @leaf() ret i32 %r }"),
            ("standalone", "define i32 @main() { ret i32 " + str(edition) + " }"),
            ("tool", "declare dllimport i32 @middle()\ndefine i32 @main() { %r = call i32 @middle() %version = add i32 %r, " + str(edition) + " ret i32 %version }"),
        ]:
            if name in ("leaf", "middle"):
                # Keep the harmless linked code stable while each library has
                # an independently distinguishable edition in its data.
                source += f"\n@fixture_edition = dllexport constant i32 {edition}\n"
            ir = source.encode()
            ctx = fn("LLVMContextCreate", p)()
            buf = fn("LLVMCreateMemoryBufferWithMemoryRangeCopy", p, s, C.c_size_t, s)(ir, len(ir), b"fixture")
            mod = p()
            assert not fn("LLVMParseIRInContext", i, p, p, C.POINTER(p), C.POINTER(s))(ctx, buf, C.byref(mod), C.byref(err)), err.value
            assert not fn("LLVMTargetMachineEmitToFile", i, p, p, s, i, C.POINTER(s))(tm, mod, os.fsencode(out/(name+".obj")), 1, C.byref(err)), err.value
            args = [linker, "-flavor", "link", "/machine:"+machine, "/nodefaultlib", "/safeseh:no", name+".obj"]
            if name == "standalone":
                for subsystem, executable in [("console", "standalone.exe"), ("windows", "standalone-gui.exe")]:
                    subprocess.run([*args, "/entry:main", "/subsystem:"+subsystem, "/out:"+executable], cwd=out, check=True)
            elif name != "tool":
                subprocess.run([*args, "/dll", "/noentry", "/out:"+name+".dll", *(["leaf.lib"] if name=="middle" else [])], cwd=out, check=True)
            else:
                for subsystem in ["console","windows"]:
                    subprocess.run([*args, "/entry:main", "/subsystem:"+subsystem, "/out:"+subsystem+".exe", "middle.lib"], cwd=out, check=True)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate-only", type=Path, help="keep sample files for native verification")
    parser.add_argument("--edition", type=int, choices=(0, 1, 2, 3), default=0, help="embed a different real return value")
    args = parser.parse_args()
    if args.generate_only:
        build(args.generate_only.resolve(), args.edition)
    else:
        with tempfile.TemporaryDirectory() as d:
            build(Path(d))
            subprocess.run(["cargo","test","--locked","--offline","-p","yezi-desktop","--lib","linked_windows_release_layouts_preserve_both_private_dlls","--","--ignored"],env={**os.environ,"YEZI_TEST_COFF_RELEASES":d},check=True)
