"""Build a native installer and inspect the installed payload on this host."""
from pathlib import Path
import tempfile, json, os, platform, sys, shutil, struct, subprocess, time
ROOT=Path(__file__).resolve().parents[1]
os.chdir(ROOT)
VERSION=json.loads(Path("package.json").read_text())["version"]
WIN=sys.platform=="win32"
ARCH={"amd64":"x64","x86_64":"x64","aarch64":"arm64","arm64":"arm64"}[platform.machine().lower()]
TARGET=("windows" if WIN else "macos")+"-"+ARCH
OUT=ROOT/"delivery"
BIN=ROOT/"src-tauri/bin"
CARGO=ROOT/"src-tauri"
EXE=".exe" if WIN else ""
NPM="npm.cmd" if WIN else "npm"
def run(*args,**kw):
    print("+",*(str(a) for a in args),flush=True)
    subprocess.run(args,check=True,**kw)
def check(f):
    if WIN:
        with f.open("rb") as s:
            assert s.read(2)==b"MZ",f
            s.seek(60);s.seek(struct.unpack("<I",s.read(4))[0])
            assert s.read(4)==b"PE\0\0",f
            assert struct.unpack("<H",s.read(2))[0]=={"arm64":0xAA64,"x64":0x8664}[ARCH],f
        print("PE",ARCH,f,flush=True)
    else:
        run("lipo",f,"-verify_arch","arm64" if ARCH=="arm64" else "x86_64")
        run("codesign","--verify","--strict",f)
def check_tools(d):
    for name in ("yt-dlp","ffmpeg","ffprobe"):
        f=d/(name+EXE)
        check(f)
        run(f,*(["--ignore-config","--version"] if name=="yt-dlp" else ["-version"]),timeout=90)
    assert (d/"guide.html").stat().st_size>10000
    assert (d/"NOTICE.txt").is_file()
def native_app(exe):
    check(exe)
    proc=subprocess.Popen([exe])
    try:
        time.sleep(5)
        if proc.poll() is not None:raise RuntimeError(f"Startup failed: {proc.returncode}")
        print("Startup OK",exe)
    finally:
        if proc.poll() is None:proc.terminate()
        proc.wait(timeout=15)
def uninstall_windows(install):
    # NSIS may return from its launcher while a temporary copy is still
    # removing files. Wait for the installed payload before deleting the test dir.
    uninstall=install/"uninstall.exe"
    if not uninstall.is_file():raise RuntimeError("Uninstaller missing")
    run(uninstall,"/S",timeout=120)
    files=[uninstall,install/"biliaudio.exe"]
    files.extend(install/"bin"/(tool+".exe") for tool in ("ffmpeg","ffprobe","yt-dlp"))
    deadline=time.monotonic()+90
    while any(f.exists() for f in files):
        if time.monotonic()>=deadline:
            raise RuntimeError(f"Uninstall incomplete: {[f.name for f in files if f.exists()]}")
        time.sleep(0.25)
    print("Uninstall OK",install,flush=True)
def windows(stem):
    files=list((CARGO/"target/release/bundle/nsis").glob("*-setup.exe"))
    if len(files)!=1:raise RuntimeError(f"Unexpected installers: {files}")
    package=OUT/(stem+"-setup.exe")
    shutil.copy2(files[0],package)
    with tempfile.TemporaryDirectory() as d:
        install=Path(d)/"BiliAudio"
        run(package,"/S","/D="+str(install),timeout=360)
        try:
            check_tools(install/"bin")
            native_app(install/"biliaudio.exe")
        finally:
            uninstall_windows(install)
def mac(stem):
    with tempfile.TemporaryDirectory() as d:
        # macOS TMPDIR often starts with the /var symlink. Tauri refuses to
        # locate resources if the executable is launched through a symlink.
        stage=Path(d).resolve(strict=True)/"stage"; stage.mkdir()
        app=stage/"BiliAudio.app"
        run("ditto",CARGO/"target/release/bundle/macos/BiliAudio.app",app)
        tools=app/"Contents/Resources/bin"
        for name in ("yt-dlp","ffmpeg","ffprobe"):
            run("codesign","--force","--sign","-",tools/name)
        run("codesign","--force","--sign","-",app)
        run("codesign","--verify","--deep","--strict",app)
        check_tools(tools)
        check(app/"Contents/MacOS/biliaudio")
        if os.getenv('GITHUB_ACTIONS')=='true':native_app(app/"Contents/MacOS/biliaudio")
        (stage/"Applications").symlink_to("/Applications")
        dmg=OUT/(stem+".dmg")
        run("hdiutil","create","-ov","-format","UDZO","-fs","HFS+","-volname","BiliAudio","-srcfolder",stage,dmg)
        run("hdiutil","verify",dmg)
def build():
    if sys.platform not in {"win32","darwin"}:raise SystemExit("Use a Windows or macOS host")
    if len(sys.argv)>1 and sys.argv[1]!=TARGET:raise SystemExit(f"Expected {sys.argv[1]}, detected {TARGET}")
    OUT.mkdir(exist_ok=True);BIN.mkdir(parents=True,exist_ok=True)
    tools=ROOT/".build/components"/TARGET/"bin"
    for tool in ("yt-dlp","ffmpeg","ffprobe"):
        target=BIN/(tool+EXE)
        shutil.copy2(tools/target.name,target)
        if not WIN:target.chmod(0o755)
    for notice in ("FFmpeg-COPYING.txt","LAME-COPYING.txt","zlib-LICENSE.txt"):
        shutil.copy2(tools/notice,BIN/notice)
    shutil.copy2(ROOT/"docs/components.txt",BIN/"NOTICE.txt")
    run(sys.executable,"scripts/guide.py","--html-only")
    check_tools(BIN)
    run(NPM,"run","build")
    run("cargo","test","--release","--locked","--features","custom-protocol",cwd=CARGO)
    run(NPM,"run","tauri","--","build","--bundles","nsis" if WIN else "app","--","--locked")
    (windows if WIN else mac)(f"BiliAudio-{VERSION}-{TARGET}")
if __name__=="__main__": build()
