"""Build lab-owned benign NSIS and MSI installers; create an Inno script only.

No operation launches an installer. Assemblers can be unpacked from signed
Debian packages or supplied from the lab's native machine.
"""
import argparse
from pathlib import Path
import subprocess

PRODUCT = "{22222222-2222-4222-8222-222222222222}"
UPGRADE = "{33333333-3333-4333-8333-333333333333}"

def build(root, makensis, wixl):
    payload = root / "v2" / "x64"
    for part in ["windows.exe", "middle.dll", "leaf.dll"]:
        if not (payload / part).is_file():
            raise SystemExit(f"missing locally linked fixture: {payload / part}")
    nsi = r'''Unicode true
Name "YeZi 048 lab fixture"
OutFile "nsis.exe"
InstallDir "$LOCALAPPDATA\YeZi048Lab"
RequestExecutionLevel user
Section
  SetOutPath "$INSTDIR"
  File "/oname=E2eExtTool.exe" "v2/x64/windows.exe"
  File "v2/x64/middle.dll"
  File "v2/x64/leaf.dll"
SectionEnd
'''
    parts = []
    refs = []
    for i, (source, dest) in enumerate([
        ("windows.exe","E2eExtTool.exe"), ("middle.dll","middle.dll"), ("leaf.dll","leaf.dll")
    ]):
        guid = '{44444444-4444-4444-8444-44444444444' + str(i) + '}'
        parts.append(f'<Component Id="Fixture{i}" Guid="{guid}" Win64="yes"><File Id="Part{i}" Name="{dest}" Source="v2/x64/{source}" KeyPath="yes"/></Component>')
        refs.append(f'<ComponentRef Id="Fixture{i}"/>')
    wxs = f'''<?xml version="1.0" encoding="utf-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
 <Product Id="{PRODUCT}" Name="YeZi 048 lab fixture" Language="1033" Version="2.0.0" Manufacturer="YeZi fixture" UpgradeCode="{UPGRADE}">
  <Package InstallerVersion="200" Compressed="yes" InstallScope="perUser"/>
  <Media Id="1" Cabinet="fixture.cab" EmbedCab="yes"/>
  <Directory Id="TARGETDIR" Name="SourceDir"><Directory Id="LocalAppDataFolder"><Directory Id="INSTALLDIR" Name="YeZi048Lab">
  {''.join(parts)}
  </Directory></Directory></Directory>
  <Feature Id="Main" Title="Lab test" Level="1">{''.join(refs)}</Feature>
 </Product>
</Wix>
'''
    iss = r'''[Setup]
AppId=YeZi048Lab
AppName=YeZi 048 lab fixture
AppVersion=2.0.0
DefaultDirName={localappdata}\YeZi048Lab
PrivilegesRequired=lowest
OutputDir=.
OutputBaseFilename=inno
[Files]
Source: "v2\x64\windows.exe"; DestDir: "{app}"; DestName: "E2eExtTool.exe"
Source: "v2\x64\middle.dll"; DestDir: "{app}"
Source: "v2\x64\leaf.dll"; DestDir: "{app}"
'''
    (root / "fixture.nsi").write_text(nsi, encoding="utf-8")
    (root / "fixture.wxs").write_text(wxs, encoding="utf-8")
    (root / "fixture.iss").write_text(iss, encoding="utf-8")
    if makensis:
        subprocess.run([makensis, "-V2", "fixture.nsi"], cwd=root, check=True)
    if wixl:
        subprocess.run([wixl, "-a", "x64", "-o", "fixture.msi", "fixture.wxs"], cwd=root, check=True)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--makensis")
    parser.add_argument("--wixl")
    args = parser.parse_args()
    build(args.root.resolve(), args.makensis, args.wixl)
