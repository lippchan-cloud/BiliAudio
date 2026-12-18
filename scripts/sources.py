"""Fetch versioned tools, checking digests before extraction or execution."""
from pathlib import Path
import hashlib,sys,subprocess,shutil,os
ROOT=Path(__file__).resolve().parents[1]
CACHE=ROOT/'.build/components/sources'
YT='https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/'
LLVM='llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64.tar.xz'
DEPS={
 'zlib-1.4.tar.gz':('https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.gz','02dd159783677a749c04adbdd02b55b8a2bcc7e054f51b76b549199a916ad584'),
 'ffmpeg-9.1.tar.xz':('https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz','1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433'),
 'lame-3.100.tar.gz':('https://deb.debian.org/debian/pool/main/l/lame/lame_3.100.orig.tar.gz','ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e'),
 LLVM:('https://github.com/mstorsjo/llvm-mingw/releases/download/20261215/'+LLVM,'7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be'),
 'yt-dlp.tar.gz':(YT+'yt-dlp.tar.gz','8376e3b29d340851a8e17fe1d061dc78c9e9ff137f0e3bc21581105039acec25'),
 'yt-dlp_macos':(YT+'yt-dlp_macos','1f5896e8d8f6a29c97ce1b9831923284cbe852d086a52b9d7286065e5bbed619'),
 'yt-dlp.exe':(YT+'yt-dlp.exe','4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6'),
 'yt-dlp_arm64.exe':(YT+'yt-dlp_arm64.exe','3d672ebda85418e572033f6239c9f93f1c93b0db4f85460a84e62333e3e2a229')
}
def fetch(name):
    url,digest=DEPS[name]
    CACHE.mkdir(parents=True,exist_ok=True)
    out=CACHE/name
    def valid(f):return f.is_file() and hashlib.sha256(f.read_bytes()).hexdigest()==digest
    if not valid(out):
        tmp=out.with_suffix(out.suffix+f'.{os.getpid()}.tmp')
        subprocess.run(['curl','-fsSL','--retry','3','--max-time','600','--proto','=https',url,'-o',str(tmp)],check=True)
        if not valid(tmp):raise ValueError('SHA-256 mismatch: '+name)
        tmp.replace(out)
    print('Verified',name,digest)
    return out
if __name__=='__main__':
    target=sys.argv[1]
    for archive in ('ffmpeg-9.1.tar.xz','lame-3.100.tar.gz','zlib-1.4.tar.gz'):fetch(archive)
    if target.startswith('windows-'):fetch(LLVM)
    if target=='sources':fetch('yt-dlp.tar.gz')
    else:
        exe=target.startswith('windows-')
        binary='yt-dlp_macos' if not exe else ('yt-dlp_arm64.exe' if target=='windows-arm64' else 'yt-dlp.exe')
        dest=ROOT/'.build/components'/target/'bin'
        dest.mkdir(exist_ok=True,parents=True)
        shutil.copyfile(fetch(binary),dest/('yt-dlp.exe' if exe else 'yt-dlp'))
