"""Cross-build two harmless fixture programs using the system LLVM C API and
Rust's Darwin linker. This does not execute macOS binaries or test Gatekeeper."""
import ctypes as C
import ctypes.util
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

def build(tmp, version="1.0.0"):
    lib = C.CDLL(ctypes.util.find_library("LLVM-19") or ctypes.util.find_library("LLVM-17"))
    V, P, S, I = None, C.c_void_p, C.c_char_p, C.c_int
    def fn(name, ret, *args):
        f = getattr(lib, name); f.argtypes = args; f.restype = ret; return f
    assert version in ("1.0.0", "2.0.0", "3.0.0")
    ir = ('@fixture_version = constant [6 x i8] c"' + version + r'\00"' + "\ndefine i32 @main() { ret i32 0 }").encode()
    ll = next(Path(subprocess.check_output(["rustc","--print","sysroot"], text=True).strip()).glob("lib/rustlib/*/bin/rust-lld"))
    bins=[]
    for family,arch,cpu,sub in [("X86","x86_64",0x01000007,3),("AArch64","arm64",0x0100000C,0)]:
        for part in ["TargetInfo","Target","TargetMC","AsmPrinter"]:
            fn("LLVMInitialize"+family+part,V)()
        ctx=fn("LLVMContextCreate",P)()
        buf=fn("LLVMCreateMemoryBufferWithMemoryRangeCopy",P,S,C.c_size_t,S)(ir,len(ir),b"fixture")
        mod,err,target=P(),S(),P()
        assert not fn("LLVMParseIRInContext",I,P,P,C.POINTER(P),C.POINTER(S))(ctx,buf,C.byref(mod),C.byref(err)),err.value
        triple=(arch+"-apple-macos11.0").encode()
        assert not fn("LLVMGetTargetFromTriple",I,S,C.POINTER(P),C.POINTER(S))(triple,C.byref(target),C.byref(err)),err.value
        tm=fn("LLVMCreateTargetMachine",P,P,S,S,S,I,I,I)(target,triple,b"generic",b"",2,0,0)
        obj=tmp/(arch+".o")
        assert not fn("LLVMTargetMachineEmitToFile",I,P,P,S,I,C.POINTER(S))(tm,mod,str(obj).encode(),1,C.byref(err)),err.value
        out=tmp/("tool-"+arch)
        subprocess.run([ll,"-flavor","darwin","-arch",arch,"-platform_version","macos","11.0","11.0","-e","_main","-o",out,obj],check=True)
        libs=tmp/("lib-"+arch)
        libs.mkdir()
        dep=libs/"libz048.dylib"
        base=[ll,"-flavor","darwin","-arch",arch,"-platform_version","macos","11.0","11.0"]
        subprocess.run([*base,"-dylib","-install_name","@rpath/libz048.dylib","-o",dep,obj],check=True)
        subprocess.run([*base,"-e","_main","-rpath","@executable_path/"+libs.name,"-needed_library",dep,"-o",tmp/("private-"+arch),obj],check=True)
        bins.append((cpu,sub,out.read_bytes()))
    offset=16384; body=bytearray(offset); struct.pack_into(">II",body,0,0xcafebabe,2)
    for i,(cpu,sub,b) in enumerate(bins):
        struct.pack_into(">IIIII",body,8+i*20,cpu,sub,offset,len(b),14)
        body.extend(b); offset=(len(body)+16383)&~16383; body.extend(bytes(offset-len(body)))
    (tmp/"tool-universal").write_bytes(body)
def build_releases(root):
    for version in ("1.0.0", "2.0.0", "3.0.0"):
        release = root/version
        release.mkdir()
        build(release, version)
    assert len({(root/v/"tool-x86_64").read_bytes() for v in ("1.0.0", "2.0.0", "3.0.0")}) == 3

if __name__=="__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--generate-releases":
        root = Path(sys.argv[2])
        root.mkdir()
        build_releases(root)
    else:
        with tempfile.TemporaryDirectory() as p:
            build(Path(p))
            subprocess.run(["cargo","test","--locked","--offline","-p","yezi-desktop","--lib","native_and_universal_linker_products_are_inspected_without_launching","--","--ignored"],check=True,env={**os.environ,"YEZI_TEST_MACHO_SAMPLES":p})
            build_releases(Path(p))
            subprocess.run(["cargo","test","--locked","--offline","-p","yezi-core","--lib","linked_macos_releases_reopen_update_recover_and_preserve_their_neighbors","--","--ignored"],check=True,env={**os.environ,"YEZI_TEST_MACHO_RELEASES":p})
