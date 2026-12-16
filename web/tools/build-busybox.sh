#!/bin/sh
# Builds busybox for wasm32-wasip1 and writes <repo>/web/busybox/busybox.wasm.
#
# This is the program half of the terminal (web/terminal.md): one module, fetched once when the
# terminal is first opened, one WebAssembly.Instance per command, argv and stdio, then proc_exit.
# Its parser is ours (web/app/shell.js) and not busybox's, because WASI preview1 has no fork, no
# exec and no spawn - so ash, hush and msh are off here, as is every applet that forks, needs a
# terminal or needs a socket. What is left is a library of one-shot programs over a tree.
#
# The module imports wasi_snapshot_preview1 and nothing else. That is a hard constraint and not
# an accident: web/tools/test-busybox.mjs prints the exact import list and fails if another
# module appears, and web/app/wasi.js answers preview1 only. busybox's own configuration cannot
# get there alone, because wasi-libc leaves out about thirty functions libbb calls unconditionally
# (fork, pipe, socket, sigaction, statfs, mkstemp, passwd lookups...). web/tools/build-busybox.sh
# supplies the missing declarations and definitions itself, into the temporary build directory, and
# every one of them answers with the honest answer for a page: -1 and ENOSYS, or the single
# identity a page has. No env.__host_* import is added and none is needed.
#
# Pinned by version and by sha256, checked on the way in and re-checked from the cache:
#   wasi-sdk 27.0  b7d4d944c88503e4f21d84af07ac293e3440b1b6210bfd7fe78e0afd92c23bc2
#   busybox 1.36.1 b8cc24c9574d809e7279c3be349795c5d5ceb6fdf19ca709f80cde50e47de314
# The busybox hash is the one busybox.net publishes beside the tarball
# (busybox-1.36.1.tar.bz2.sha256). wasi-sdk publishes no hash file for its release assets, so
# that pin is the digest of the asset GitHub reports at 124,790,235 bytes.
#
# Both tarballs are cached under ${XDG_CACHE_HOME:-$HOME/.cache}/rscode-web/busybox, with the
# extracted wasi-sdk beside them, so a second run costs no network: 16 s here, against 127 MB of
# downloads on the first. The busybox tree is unpacked fresh on every run and built in a temporary
# directory, because a tree reused across a configuration change keeps objects and generated
# Kbuild files from the old configuration - which is how a build compiles applets its own .config
# has already turned off. Two runs of this script on one machine produce the same bytes.
#
# Usage: sh web/tools/build-busybox.sh
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$here/.." && pwd)
out=$here/busybox
cache=${XDG_CACHE_HOME:-$HOME/.cache}/rscode-web/busybox

WASI_SDK_VERSION=27.0
WASI_SDK_TARBALL=wasi-sdk-$WASI_SDK_VERSION-x86_64-linux.tar.gz
WASI_SDK_SHA256=b7d4d944c88503e4f21d84af07ac293e3440b1b6210bfd7fe78e0afd92c23bc2
WASI_SDK_URL=https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-27/$WASI_SDK_TARBALL

BUSYBOX_VERSION=1.36.1
BUSYBOX_TARBALL=busybox-$BUSYBOX_VERSION.tar.bz2
BUSYBOX_SHA256=b8cc24c9574d809e7279c3be349795c5d5ceb6fdf19ca709f80cde50e47de314
BUSYBOX_URL=https://busybox.net/downloads/$BUSYBOX_TARBALL

nproc=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)

say() { printf '%s\n' "$*"; }
die() { printf '%s\n' "$*" >&2; exit 1; }

# fetch <url> <sha256> <path>: download unless the cached file is already right, then verify.
# A cached tarball is verified on every run - the hash is the pin, not the file's existence.
fetch() {
	url=$1; sha=$2; path=$3
	if [ -f "$path" ]; then
		if echo "$sha  $path" | sha256sum -c - >/dev/null 2>&1; then
			say "cached $path"
			return 0
		fi
		say "cached $path does not match its pinned sha256, fetching again"
		rm -f "$path"
	fi
	say "fetching $url"
	curl -fsSL --retry 3 -o "$path.part" "$url" || die "download failed: $url"
	echo "$sha  $path.part" | sha256sum -c - >/dev/null || {
		rm -f "$path.part"
		die "$url does not match the pinned sha256 $sha"
	}
	mv "$path.part" "$path"
}

mkdir -p "$cache"

# ---------------------------------------------------------------- toolchain and sources

fetch "$WASI_SDK_URL" "$WASI_SDK_SHA256" "$cache/$WASI_SDK_TARBALL"
fetch "$BUSYBOX_URL" "$BUSYBOX_SHA256" "$cache/$BUSYBOX_TARBALL"

wasi=$cache/wasi-sdk-$WASI_SDK_VERSION
if [ ! -x "$wasi/bin/clang" ]; then
	say "extracting $WASI_SDK_TARBALL"
	rm -rf "$wasi" "$wasi.tmp"
	mkdir -p "$wasi.tmp"
	tar xzf "$cache/$WASI_SDK_TARBALL" -C "$wasi.tmp"
	mv "$wasi.tmp"/wasi-sdk-* "$wasi"
	rmdir "$wasi.tmp"
fi
clang=$wasi/bin/clang
[ -x "$clang" ] || die "no clang at $clang"

work=$(mktemp -d "${TMPDIR:-/tmp}/busybox-wasm.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

say "unpacking $BUSYBOX_TARBALL"
tar xjf "$cache/$BUSYBOX_TARBALL" -C "$work"
bb=$work/busybox-$BUSYBOX_VERSION

# ---------------------------------------------------------------- what wasm32-wasip1 lacks

# The declarations and definitions wasi-libc does not ship, written here rather than kept in the
# tree: they are part of this build and they change with it. Each file says what it is for.
compat=$work/wasi-compat
mkdir -p "$compat/include/sys" "$compat/include/net"

cat > "$compat/include/wasi_compat.h" <<'COMPAT_H'
/* What wasm32-wasip1 and wasi-libc do not have, force-included into every busybox translation
 * unit.
 *
 * wasi-libc leaves out fork, exec, pipes, file ownership, device nodes, ptys and most of the
 * socket surface, and it also removes the declarations of the functions it does not implement,
 * so busybox code that mentions them stops at "call to undeclared function". Every function
 * declared here is defined in wasi_stubs.c with the honest answer for a page: -1 with ENOSYS,
 * or the single identity a page has. None of them is a working implementation of anything. */
#ifndef WASI_COMPAT_H
#define WASI_COMPAT_H 1

/* .S files are preprocessed too (busybox carries x86 SHA extension assembly), and they must not
 * see C declarations - the assembler rejects them. */
#ifndef __ASSEMBLER__

#include <features.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdio.h>
#include <sys/types.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <signal.h>
#include <termios.h>
#include <time.h>

/* ioctl request numbers. wasi-libc's ioctl.h keeps only the WASI ones, and busybox computes a
 * handful of Linux ioctls while compiling. */
#ifndef _IOC
#define _IOC_NRBITS 8
#define _IOC_TYPEBITS 8
#define _IOC_SIZEBITS 14
#define _IOC_NRSHIFT 0
#define _IOC_TYPESHIFT (_IOC_NRSHIFT + _IOC_NRBITS)
#define _IOC_SIZESHIFT (_IOC_TYPESHIFT + _IOC_TYPEBITS)
#define _IOC_DIRSHIFT (_IOC_SIZESHIFT + _IOC_SIZEBITS)
#define _IOC_NONE 0U
#define _IOC_WRITE 1U
#define _IOC_READ 2U
#define _IOC(dir, type, nr, size) \
	(((dir) << _IOC_DIRSHIFT) | ((type) << _IOC_TYPESHIFT) | ((nr) << _IOC_NRSHIFT) | ((size) << _IOC_SIZESHIFT))
#define _IO(type, nr) _IOC(_IOC_NONE, (type), (nr), 0)
#define _IOR(type, nr, size) _IOC(_IOC_READ, (type), (nr), sizeof(size))
#define _IOW(type, nr, size) _IOC(_IOC_WRITE, (type), (nr), sizeof(size))
#define _IOWR(type, nr, size) _IOC(_IOC_READ | _IOC_WRITE, (type), (nr), sizeof(size))
#endif

/* The window size: preview1 has no terminal, but busybox asks for it and prints the answer. */
struct winsize {
	unsigned short ws_row, ws_col, ws_xpixel, ws_ypixel;
};
#ifndef TIOCGWINSZ
#define TIOCGWINSZ 0x5413
#define TIOCSWINSZ 0x5414
#endif

/* One identity: a page is uid 0 gid 0 and nothing it can reach belongs to anybody else. */
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
int setuid(uid_t);
int setgid(gid_t);
int seteuid(uid_t);
int setegid(gid_t);
int setgroups(size_t, const gid_t *);
int getgroups(int, gid_t *);
int chown(const char *, uid_t, gid_t);
int fchown(int, uid_t, gid_t);
int lchown(const char *, uid_t, gid_t);
mode_t umask(mode_t);
char *getlogin(void);
int getlogin_r(char *, size_t);
pid_t getppid(void);

/* No children: preview1 has no fork, no exec, no spawn, no wait, no session. */
pid_t fork(void);
pid_t vfork(void);
pid_t setsid(void);
int execv(const char *, char *const[]);
int execve(const char *, char *const[], char *const[]);
int execvp(const char *, char *const[]);
int execl(const char *, const char *, ...);
int execlp(const char *, const char *, ...);
int execle(const char *, const char *, ...);
int system(const char *);
FILE *popen(const char *, const char *);
int pclose(FILE *);
pid_t wait(int *);
pid_t waitpid(pid_t, int *, int);

/* Signals: wasi-libc emulates signal() and raise() under -D_WASI_EMULATED_SIGNAL and hides the
 * rest of <signal.h> even then. */
typedef struct { unsigned long __val[128 / sizeof(long)]; } wasi_sigset_t;
struct sigaction {
	void (*sa_handler)(int);
	wasi_sigset_t sa_mask;
	int sa_flags;
	void (*sa_restorer)(void);
};
#define SIG_BLOCK 0
#define SIG_UNBLOCK 1
#define SIG_SETMASK 2
#define SA_RESTART 0x10000000
#define SA_NOCLDSTOP 1
int aasigaction(int, const struct sigaction *, struct sigaction *);
int sigaction(int, const struct sigaction *, struct sigaction *);
int sigprocmask(int, const wasi_sigset_t *, wasi_sigset_t *);
int sigemptyset(wasi_sigset_t *);
int sigfillset(wasi_sigset_t *);
int sigaddset(wasi_sigset_t *, int);
int sigdelset(wasi_sigset_t *, int);
int sigismember(const wasi_sigset_t *, int);
int sigsuspend(const wasi_sigset_t *);
int kill(pid_t, int);
unsigned int alarm(unsigned int);
int acct(const char *);

/* No terminal: /dev/tty is not there and termios is a set of enums. */
int openpty(int *, int *, char *, const void *, const void *);
int forkpty(int *, char *, const void *, const void *);
int posix_openpt(int);
int grantpt(int);
int unlockpt(int);
char *ptsname(int);
int ptsname_r(int, char *, size_t);
int ttyname_r(int, char *, size_t);

/* No pipes, no root to change to, no device nodes, no FIFOs. */
int pipe(int *);
int pipe2(int *, int);
int chroot(const char *);
int fchdir(int);
int mknod(const char *, mode_t, dev_t);
int mkfifo(const char *, mode_t);

/* No descriptor duplication: preview1 renumbers a descriptor, it does not copy one. */
int dup(int);
int dup2(int, int);

/* No clock to set: the host owns the time. Writeback is the shim's business. */
int clock_settime(clockid_t, const struct timespec *);
int settimeofday(const struct timeval *, const void *);
void sync(void);
int syncfs(int);

/* Temporary names. wasi-libc drops mkstemp/mkdtemp/mktemp with the rest of musl's file-creating
 * calls, and busybox's mktemp, cp and run-parts need them. */
int mkstemp(char *);
int mkostemp(char *, int);
char *mkdtemp(char *);
char *mktemp(char *);

/* Sockets. wasi-libc implements accept() and no other call of the BSD surface busybox uses, and
 * our shim answers no sock_* at all (web/terminal.md), so these all fail. */
#define SO_REUSEADDR 2
#define SO_KEEPALIVE 9
#define SO_BROADCAST 6
#define NI_NUMERICHOST 1
#define NI_NUMERICSERV 2
#define NI_NAMEREQD 8
struct servent {
	char *s_name;
	char **s_aliases;
	int s_port;
	char *s_proto;
};
int socket(int, int, int);
int bind(int, const struct sockaddr *, socklen_t);
int listen(int, int);
int connect(int, const struct sockaddr *, socklen_t);
int setsockopt(int, int, int, const void *, socklen_t);
ssize_t sendto(int, const void *, size_t, int, const struct sockaddr *, socklen_t);
int getsockname(int, struct sockaddr *, socklen_t *);
int getpeername(int, struct sockaddr *, socklen_t *);
int getnameinfo(const struct sockaddr *, socklen_t, char *, socklen_t, char *, socklen_t, int);
struct servent *getservbyname(const char *, const char *);
char *inet_ntoa(struct in_addr);
unsigned if_nametoindex(const char *);
char *if_indextoname(unsigned, char *);

/* wasi-libc's struct sockaddr_un has a family and no path, because preview1 has no unix sockets.
 * libbb writes sun_path, so the field is put back here; the calls that would use it fail. */
#define __wasilibc___struct_sockaddr_un_h 1
struct sockaddr_un {
	unsigned short sun_family;
	char sun_path[108];
};

#endif /* !__ASSEMBLER__ */

#endif /* WASI_COMPAT_H */
COMPAT_H

cat > "$compat/include/paths.h" <<'PATHS_H'
#ifndef _PATHS_H
#define _PATHS_H
/* wasi-libc ships no <paths.h>; libbb includes it for these names and the tree's paths are the
 * shell's business, not busybox's. */
#define _PATH_BSHELL "/bin/sh"
#define _PATH_CONSOLE "/dev/console"
#define _PATH_DEVNULL "/dev/null"
#define _PATH_DEVZERO "/dev/zero"
#define _PATH_DEVTTY "/dev/tty"
#define _PATH_TTY "/dev/tty"
#define _PATH_MOUNTED "/proc/mounts"
#define _PATH_MNTTAB "/etc/fstab"
#define _PATH_UTMP "/var/run/utmp"
#define _PATH_WTMP "/var/log/wtmp"
#define _PATH_LASTLOG "/var/log/lastlog"
#define _PATH_PASSWD "/etc/passwd"
#define _PATH_GROUP "/etc/group"
#define _PATH_SHADOW "/etc/shadow"
#define _PATH_TMP "/tmp/"
#define _PATH_VARRUN "/var/run/"
#endif
PATHS_H

cat > "$compat/include/pwd.h" <<'PWD_H'
#ifndef _PWD_H
#define _PWD_H
/* wasi-libc has no <pwd.h>. wasi_stubs.c answers with one entry. */
#include <features.h>
#define __NEED_size_t
#define __NEED_uid_t
#define __NEED_gid_t
#include <bits/alltypes.h>
struct passwd {
	char *pw_name;
	char *pw_passwd;
	uid_t pw_uid;
	gid_t pw_gid;
	char *pw_gecos;
	char *pw_dir;
	char *pw_shell;
};
void setpwent(void);
void endpwent(void);
struct passwd *getpwent(void);
struct passwd *getpwuid(uid_t);
struct passwd *getpwnam(const char *);
#endif
PWD_H

cat > "$compat/include/grp.h" <<'GRP_H'
#ifndef _GRP_H
#define _GRP_H
/* wasi-libc has no <grp.h>. wasi_stubs.c answers with one entry. */
#include <features.h>
#define __NEED_size_t
#define __NEED_gid_t
#include <bits/alltypes.h>
struct group {
	char *gr_name;
	char *gr_passwd;
	gid_t gr_gid;
	char **gr_mem;
};
void setgrent(void);
void endgrent(void);
struct group *getgrent(void);
struct group *getgrgid(gid_t);
struct group *getgrnam(const char *);
#endif
GRP_H

cat > "$compat/include/netdb.h" <<'NETDB_H'
#ifndef _NETDB_H
#define _NETDB_H
/* wasi-libc has no <netdb.h> at all, and libbb includes it unconditionally. Nothing in the
 * module resolves a name; wasi_stubs.c fails every call. */
#include <features.h>
#include <stdint.h>
#include <sys/socket.h>
struct addrinfo {
	int ai_flags, ai_family, ai_socktype, ai_protocol;
	socklen_t ai_addrlen;
	struct sockaddr *ai_addr;
	char *ai_canonname;
	struct addrinfo *ai_next;
};
struct hostent {
	char *h_name;
	char **h_aliases;
	int h_addrtype;
	int h_length;
	char **h_addr_list;
};
#define AI_PASSIVE 0x01
#define AI_CANONNAME 0x02
#define AI_NUMERICHOST 0x04
#define EAI_BADFLAGS (-1)
#define EAI_NONAME (-2)
#define EAI_AGAIN (-3)
#define EAI_FAIL (-4)
#define EAI_FAMILY (-6)
#define EAI_SOCKTYPE (-7)
#define EAI_SERVICE (-8)
#define EAI_MEMORY (-10)
#define EAI_SYSTEM (-11)
int getaddrinfo(const char *, const char *, const struct addrinfo *, struct addrinfo **);
void freeaddrinfo(struct addrinfo *);
const char *gai_strerror(int);
struct hostent *gethostbyname(const char *);
extern int h_errno;
const char *hstrerror(int);
#endif
NETDB_H

cat > "$compat/include/sys/wait.h" <<'WAIT_H'
#ifndef _SYS_WAIT_H
#define _SYS_WAIT_H
/* wasi-libc has no <sys/wait.h>: there is no child to wait for. The macros are what libbb and
 * the archive code compile against. */
#include <features.h>
#define __NEED_pid_t
#include <bits/alltypes.h>
#define WNOHANG 1
#define WUNTRACED 2
#define WEXITSTATUS(s) (((s) & 0xff00) >> 8)
#define WTERMSIG(s) ((s) & 0x7f)
#define WSTOPSIG(s) WEXITSTATUS(s)
#define WIFEXITED(s) (!WTERMSIG(s))
#define WIFSIGNALED(s) (((signed char)(((s) & 0x7f) + 1) >> 1) > 0)
#define WIFSTOPPED(s) (((s) & 0xff) == 0x7f)
pid_t wait(int *);
pid_t waitpid(pid_t, int *, int);
#endif
WAIT_H

cat > "$compat/include/sys/sysmacros.h" <<'SYSMACROS_H'
#ifndef _SYS_SYSMACROS_H
#define _SYS_SYSMACROS_H
/* wasi-libc has no <sys/sysmacros.h>; musl's encoding, for ls -l's device column. */
#define major(x) ((unsigned)((((x) >> 31) & 0xfffff000) | (((x) >> 8) & 0xfff)))
#define minor(x) ((unsigned)((((x) >> 12) & 0xffffff00) | ((x) & 0xff)))
#define makedev(x, y) ((dev_t)((((x) & 0xfffff000ULL) << 32) | (((x) & 0xfffULL) << 8) | (((y) & 0xffffff00ULL) << 12) | ((y) & 0xff)))
#endif
SYSMACROS_H

cat > "$compat/include/mntent.h" <<'MNTENT_H'
#ifndef _MNTENT_H
#define _MNTENT_H
/* wasi-libc has no <mntent.h>, and busybox's df reads the mount table with it. There is no
 * mount table in a page, so mntent_stub.c answers "none" and df takes its own paths. */
#include <stdio.h>
#define MOUNTED "/proc/mounts"
struct mntent {
	char *mnt_fsname;
	char *mnt_dir;
	char *mnt_type;
	char *mnt_opts;
	int mnt_freq;
	int mnt_passno;
};
FILE *setmntent(const char *, const char *);
struct mntent *getmntent(FILE *);
struct mntent *getmntent_r(FILE *, struct mntent *, char *, int);
int endmntent(FILE *);
char *hasmntopt(const struct mntent *, const char *);
#endif
MNTENT_H

cat > "$compat/include/sys/statfs.h" <<'STATFS_H'
#ifndef _SYS_STATFS_H
#define _SYS_STATFS_H
/* wasi-libc has statvfs and no statfs, and busybox's `stat -f` and libbb's find_mount_point read
 * the Linux struct. This is musl's layout, filled in from statvfs by wasi_stubs.c. */
#include <sys/types.h>
typedef struct { int __val[2]; } fsid_t;
struct statfs {
	unsigned long f_type, f_bsize;
	fsblkcnt_t f_blocks, f_bfree, f_bavail;
	fsfilcnt_t f_files, f_ffree;
	fsid_t f_fsid;
	unsigned long f_namelen, f_frsize, f_flags, f_spare[4];
};
int statfs(const char *, struct statfs *);
int fstatfs(int, struct statfs *);
#endif
STATFS_H

cat > "$compat/include/net/if.h" <<'IF_H'
#ifndef _NET_IF_H
#define _NET_IF_H
/* wasi-libc has no interfaces; libbb's xconnect includes this header for the two calls below. */
#define IF_NAMESIZE 16
unsigned if_nametoindex(const char *);
char *if_indextoname(unsigned, char *);
#endif
IF_H

cat > "$compat/include/termios.h" <<'TERMIOS_H'
#ifndef _TERMIOS_H
#define _TERMIOS_H
/* wasi-libc has no <termios.h>. libbb includes it and stty-less code compiles against the flags;
 * wasi_stubs.c fails every call with ENOTTY, which is what /dev/tty answers in a page. */
#include <features.h>
#define __NEED_pid_t
#include <bits/alltypes.h>
typedef unsigned char cc_t;
typedef unsigned int speed_t;
typedef unsigned int tcflag_t;
#define NCCS 32
struct termios {
	tcflag_t c_iflag, c_oflag, c_cflag, c_lflag;
	cc_t c_line;
	cc_t c_cc[NCCS];
	speed_t __c_ispeed, __c_ospeed;
};
#define TCSANOW 0
#define TCSADRAIN 1
#define TCSAFLUSH 2
#define TCIFLUSH 0
#define TCOFLUSH 1
#define TCIOFLUSH 2
#define IGNBRK 0x0001
#define BRKINT 0x0002
#define IGNPAR 0x0004
#define PARMRK 0x0008
#define INPCK 0x0010
#define ISTRIP 0x0020
#define INLCR 0x0040
#define IGNCR 0x0080
#define ICRNL 0x0100
#define IXON 0x0200
#define IXOFF 0x0400
#define OPOST 0x0001
#define ONLCR 0x0004
#define CS8 0x0030
#define CREAD 0x0080
#define B0 0
#define B50 1
#define B75 2
#define B110 3
#define B134 4
#define B150 5
#define B200 6
#define B300 7
#define B600 8
#define B1200 9
#define B1800 10
#define B2400 11
#define B4800 12
#define B9600 13
#define B19200 14
#define B38400 15
#define B57600 4097
#define B115200 4098
#define B230400 4099
#define B460800 4100
#define B500000 4101
#define B576000 4102
#define B921600 4103
#define B1000000 4104
#define B1152000 4105
#define B1500000 4106
#define B2000000 4107
#define B2500000 4108
#define B3000000 4109
#define B3500000 4110
#define B4000000 4111
#define ECHO 0x0008
#define ECHOE 0x0010
#define ECHOK 0x0020
#define ECHONL 0x0040
#define ICANON 0x0002
#define ISIG 0x0001
#define IEXTEN 0x8000
#define VINTR 0
#define VQUIT 1
#define VERASE 2
#define VKILL 3
#define VEOF 4
#define VTIME 5
#define VMIN 6
#define VSTART 8
#define VSTOP 9
#define VSUSP 10
int tcgetattr(int, struct termios *);
int tcsetattr(int, int, const struct termios *);
int tcflush(int, int);
int tcdrain(int);
speed_t cfgetospeed(const struct termios *);
int cfsetospeed(struct termios *, speed_t);
pid_t tcgetpgrp(int);
#endif
TERMIOS_H

cat > "$compat/wasi_stubs.c" <<'STUBS_C'
/* wasi_stubs.c - the answers wasi-libc does not give (see wasi_compat.h).
 *
 * Every function here is what a page can honestly say. Nothing fakes success where the page
 * could not do the work: fork and pipe and socket return -1 with ENOSYS, signals are recorded
 * and never delivered, and the only thing that succeeds is what a tree with one identity can
 * really answer - uid 0, its passwd entry, and a temporary file created through the shim. */
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <net/if.h>
#include <pwd.h>
#include <grp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <sys/statvfs.h>
#include <sys/types.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#include "wasi_compat.h"

static int enosys(void) { errno = ENOSYS; return -1; }

/* One identity. */
uid_t getuid(void) { return 0; }
uid_t geteuid(void) { return 0; }
gid_t getgid(void) { return 0; }
gid_t getegid(void) { return 0; }
pid_t getppid(void) { return 0; }
int setuid(uid_t u) { (void)u; return 0; }
int setgid(gid_t g) { (void)g; return 0; }
int seteuid(uid_t u) { (void)u; return 0; }
int setegid(gid_t g) { (void)g; return 0; }
int setgroups(size_t n, const gid_t *l) { (void)n; (void)l; return 0; }
int getgroups(int n, gid_t *l) { if (n > 0 && l) { l[0] = 0; return 1; } return 0; }
int chown(const char *p, uid_t u, gid_t g) { (void)p; (void)u; (void)g; return 0; }
int fchown(int fd, uid_t u, gid_t g) { (void)fd; (void)u; (void)g; return 0; }
int lchown(const char *p, uid_t u, gid_t g) { (void)p; (void)u; (void)g; return 0; }
char *getlogin(void) { return NULL; }
int getlogin_r(char *b, size_t n) { (void)b; (void)n; return ENOSYS; }

static mode_t the_umask = 022;
mode_t umask(mode_t m) { mode_t old = the_umask; the_umask = m; return old; }

/* No children. */
pid_t fork(void) { return -1; }
pid_t vfork(void) { return -1; }
pid_t setsid(void) { return enosys(); }
int execv(const char *p, char *const a[]) { (void)p; (void)a; return enosys(); }
int execve(const char *p, char *const a[], char *const e[]) { (void)p; (void)a; (void)e; return enosys(); }
int execvp(const char *p, char *const a[]) { (void)p; (void)a; return enosys(); }
int execl(const char *p, const char *a, ...) { (void)p; (void)a; return enosys(); }
int execlp(const char *p, const char *a, ...) { (void)p; (void)a; return enosys(); }
int execle(const char *p, const char *a, ...) { (void)p; (void)a; return enosys(); }
int system(const char *c) { (void)c; return enosys(); }
FILE *popen(const char *c, const char *m) { (void)c; (void)m; errno = ENOSYS; return NULL; }
int pclose(FILE *f) { (void)f; return enosys(); }
/* No child to wait for: this is the answer an empty process table gives. */
pid_t wait(int *st) { (void)st; errno = ECHILD; return -1; }
pid_t waitpid(pid_t p, int *st, int o) { (void)p; (void)st; (void)o; errno = ECHILD; return -1; }

/* Signals: emulated by wasi-libc as far as signal() and raise(); sigaction forwards to it so a
 * program that installs a handler compiles and runs, and nothing ever delivers one. */
static struct sigaction the_actions[32] = { { 0 } };
int sigaction(int sig, const struct sigaction *act, struct sigaction *old) {
	if (sig < 0 || sig >= 32) { errno = EINVAL; return -1; }
	if (old) *old = the_actions[sig];
	if (act) {
		the_actions[sig] = *act;
		signal(sig, act->sa_handler);
	}
	return 0;
}
int sigemptyset(wasi_sigset_t *s) { memset(s, 0, sizeof(*s)); return 0; }
int sigfillset(wasi_sigset_t *s) { memset(s, 0xff, sizeof(*s)); return 0; }
int sigaddset(wasi_sigset_t *s, int sig) { s->__val[0] |= 1ul << (sig & 63); return 0; }
int sigdelset(wasi_sigset_t *s, int sig) { s->__val[0] &= ~(1ul << (sig & 63)); return 0; }
int sigismember(const wasi_sigset_t *s, int sig) { return (s->__val[0] >> (sig & 63)) & 1; }
int sigprocmask(int how, const wasi_sigset_t *set, wasi_sigset_t *old) {
	(void)how; (void)set;
	if (old) memset(old, 0, sizeof(*old));
	return 0;
}
int sigsuspend(const wasi_sigset_t *m) { (void)m; errno = EINTR; return -1; }
int kill(pid_t pid, int sig) { (void)pid; (void)sig; return enosys(); }
unsigned int alarm(unsigned int s) { (void)s; return 0; }
int acct(const char *p) { (void)p; return enosys(); }

/* No terminal: every termios call reports ENOTTY, which is what /dev/tty answers here. */
int tcgetattr(int fd, struct termios *t) { (void)fd; (void)t; errno = ENOTTY; return -1; }
int tcsetattr(int fd, int act, const struct termios *t) { (void)fd; (void)act; (void)t; errno = ENOTTY; return -1; }
int tcdrain(int fd) { (void)fd; errno = ENOTTY; return -1; }
int tcflush(int fd, int q) { (void)fd; (void)q; errno = ENOTTY; return -1; }
speed_t cfgetospeed(const struct termios *t) { (void)t; return 0; }
int cfsetospeed(struct termios *t, speed_t s) { (void)t; (void)s; return 0; }
pid_t tcgetpgrp(int fd) { (void)fd; errno = ENOTTY; return -1; }
int openpty(int *a, int *b, char *n, const void *t, const void *w) { (void)a; (void)b; (void)n; (void)t; (void)w; return enosys(); }
int forkpty(int *a, char *n, const void *t, const void *w) { (void)a; (void)n; (void)t; (void)w; return enosys(); }
int posix_openpt(int f) { (void)f; return enosys(); }
int grantpt(int fd) { (void)fd; return enosys(); }
int unlockpt(int fd) { (void)fd; return enosys(); }
char *ptsname(int fd) { (void)fd; return NULL; }
int ptsname_r(int fd, char *b, size_t n) { (void)fd; (void)b; (void)n; errno = ENOTTY; return ENOTTY; }
int ttyname_r(int fd, char *b, size_t n) { (void)fd; (void)b; (void)n; errno = ENOTTY; return ENOTTY; }

/* No pipes, no chroot, no node types. */
int pipe(int *fds) { (void)fds; return enosys(); }
int pipe2(int *fds, int flags) { (void)fds; (void)flags; return enosys(); }
int chroot(const char *p) { (void)p; return enosys(); }
int fchdir(int fd) { (void)fd; return enosys(); }
int mknod(const char *p, mode_t m, dev_t d) { (void)p; (void)m; (void)d; return enosys(); }
int mkfifo(const char *p, mode_t m) { (void)p; (void)m; return enosys(); }

/* No descriptor copying. */
int dup(int fd) { (void)fd; return enosys(); }
int dup2(int fd, int to) { (void)fd; (void)to; return enosys(); }

/* No clock to set, no writeback to ask for. */
int clock_settime(clockid_t id, const struct timespec *ts) { (void)id; (void)ts; return enosys(); }
int settimeofday(const struct timeval *tv, const void *tz) { (void)tv; (void)tz; return enosys(); }
void sync(void) {}
int syncfs(int fd) { (void)fd; return 0; }

/* No sockets. The shim answers no sock_*, so these never reach the host. */
int socket(int d, int t, int p) { (void)d; (void)t; (void)p; return enosys(); }
int bind(int fd, const struct sockaddr *a, socklen_t n) { (void)fd; (void)a; (void)n; return enosys(); }
int listen(int fd, int n) { (void)fd; (void)n; return enosys(); }
int connect(int fd, const struct sockaddr *a, socklen_t n) { (void)fd; (void)a; (void)n; return enosys(); }
int setsockopt(int fd, int l, int o, const void *v, socklen_t n) { (void)fd; (void)l; (void)o; (void)v; (void)n; return enosys(); }
ssize_t sendto(int fd, const void *b, size_t n, int f, const struct sockaddr *a, socklen_t l) {
	(void)fd; (void)b; (void)n; (void)f; (void)a; (void)l;
	return enosys();
}
int getsockname(int fd, struct sockaddr *a, socklen_t *n) { (void)fd; (void)a; (void)n; return enosys(); }
int getpeername(int fd, struct sockaddr *a, socklen_t *n) { (void)fd; (void)a; (void)n; return enosys(); }
int getnameinfo(const struct sockaddr *a, socklen_t l, char *h, socklen_t hl, char *s, socklen_t sl, int f) {
	(void)a; (void)l; (void)h; (void)hl; (void)s; (void)sl; (void)f;
	errno = ENOSYS;
	return -1;
}
struct servent *getservbyname(const char *n, const char *p) { (void)n; (void)p; errno = ENOSYS; return NULL; }
char *inet_ntoa(struct in_addr a) { (void)a; errno = ENOSYS; return NULL; }
unsigned if_nametoindex(const char *n) { (void)n; errno = ENOSYS; return 0; }
char *if_indextoname(unsigned i, char *b) { (void)i; (void)b; errno = ENOSYS; return NULL; }

/* No name resolution either. libbb's herror_msg defines h_errno itself when the libc does not. */
const char *hstrerror(int e) { (void)e; return "no name resolution"; }
struct hostent *gethostbyname(const char *n) { (void)n; errno = ENOSYS; return NULL; }

/* passwd and group: one entry, so `id` and `ls -l` name what they see. */
static char root_name[] = "root";
static char root_x[] = "x";
static char root_dir[] = "/";
static char root_shell[] = "/bin/sh";
static struct passwd the_pw = { root_name, root_x, 0, 0, root_name, root_dir, root_shell };
struct passwd *getpwuid(uid_t u) { (void)u; return &the_pw; }
struct passwd *getpwnam(const char *n) { (void)n; return &the_pw; }
struct passwd *getpwent(void) { return NULL; }
void setpwent(void) {}
void endpwent(void) {}

static char *no_members[] = { NULL };
static struct group the_gr = { root_name, root_x, 0, no_members };
struct group *getgrgid(gid_t g) { (void)g; return &the_gr; }
struct group *getgrnam(const char *n) { (void)n; return &the_gr; }
struct group *getgrent(void) { return NULL; }
void setgrent(void) {}
void endgrent(void) {}

/* statfs(2) over statvfs(3), which wasi-libc does have: one implementation for `stat -f` and
 * libbb's find_mount_point. What it reports is whatever the shim's statvfs answers. */
static void vfs_to_fs(const struct statvfs *v, struct statfs *s) {
	memset(s, 0, sizeof(*s));
	s->f_bsize = v->f_bsize;
	s->f_frsize = v->f_frsize;
	s->f_blocks = v->f_blocks;
	s->f_bfree = v->f_bfree;
	s->f_bavail = v->f_bavail;
	s->f_files = v->f_files;
	s->f_ffree = v->f_ffree;
	s->f_namelen = v->f_namemax;
	s->f_fsid.__val[0] = (int)v->f_fsid;
}
int statfs(const char *path, struct statfs *out) {
	struct statvfs v;
	if (statvfs(path, &v) != 0) return -1;
	vfs_to_fs(&v, out);
	return 0;
}
int fstatfs(int fd, struct statfs *out) {
	struct statvfs v;
	if (fstatvfs(fd, &v) != 0) return -1;
	vfs_to_fs(&v, out);
	return 0;
}

/* Temporary names: the template's trailing run of 'X' is replaced, and a name that already
 * exists is drawn again, which is what mkstemp(3) promises. The bytes come from the shim's
 * random_get through getentropy, and from the clock if the host has no entropy source. */
static void randname(char *tmpl) {
	static const char alphabet[] = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
	unsigned char rnd[8];
	char *p = tmpl + strlen(tmpl);
	size_t n = 0, i;
	while (p > tmpl && p[-1] == 'X') { p--; n++; }
	if (n > sizeof(rnd)) n = sizeof(rnd);
	if (getentropy(rnd, n) != 0) {
		struct timespec ts;
		unsigned long seed;
		clock_gettime(CLOCK_REALTIME, &ts);
		seed = (unsigned long)ts.tv_nsec ^ (unsigned long)ts.tv_sec;
		for (i = 0; i < n; i++) rnd[i] = (unsigned char)(seed >> (i & 7));
	}
	for (i = 0; i < n; i++) p[i] = alphabet[rnd[i] % (sizeof(alphabet) - 1)];
}

int mkstemp(char *tmpl) { return mkostemp(tmpl, 0); }

int mkostemp(char *tmpl, int flags) {
	int i;
	for (i = 0; i < 100; i++) {
		int fd;
		randname(tmpl);
		fd = open(tmpl, O_RDWR | O_CREAT | O_EXCL | flags, 0600);
		if (fd >= 0) return fd;
		if (errno != EEXIST) return -1;
	}
	errno = EEXIST;
	return -1;
}

char *mkdtemp(char *tmpl) {
	int i;
	for (i = 0; i < 100; i++) {
		randname(tmpl);
		if (mkdir(tmpl, 0700) == 0) return tmpl;
		if (errno != EEXIST) return NULL;
	}
	errno = EEXIST;
	return NULL;
}

char *mktemp(char *tmpl) {
	struct stat st;
	int i;
	for (i = 0; i < 100; i++) {
		randname(tmpl);
		if (lstat(tmpl, &st) != 0 && errno == ENOENT) return tmpl;
	}
	errno = EEXIST;
	return NULL;
}
STUBS_C

cat > "$compat/mntent_stub.c" <<'MNTENT_C'
/* No mount table: preview1 has no /proc and a page's tree is not a filesystem tree. */
#include <errno.h>
#include <stdio.h>
#include <mntent.h>
FILE *setmntent(const char *f, const char *m) { (void)f; (void)m; errno = ENOENT; return NULL; }
struct mntent *getmntent(FILE *f) { (void)f; return NULL; }
struct mntent *getmntent_r(FILE *f, struct mntent *m, char *b, int n) { (void)f; (void)m; (void)b; (void)n; return NULL; }
int endmntent(FILE *f) { (void)f; return 1; }
char *hasmntopt(const struct mntent *m, const char *o) { (void)m; (void)o; return NULL; }
MNTENT_C

# ---------------------------------------------------------------- configure

# busybox's platform detection assumes a Linux libc: it defines HAVE_MNTENT_H, HAVE_WAIT3 and
# HAVE_DEV_FD and only undefines them for the BSDs, macOS and Cygwin. wasi-libc has none of the
# three, so the one source change this build makes is that block. (mntent.h is kept and shimmed
# above, because df reads the mount table through it.)
if ! grep -q '__wasi__' "$bb/include/platform.h"; then
	sed -i 's|^#if defined(__UCLIBC__)$|#if defined(__wasi__)\n/* wasm32-wasip1: wasi-libc carries none of the Linux headers or syscalls behind these. */\n# undef HAVE_NET_ETHERNET_H\n# undef HAVE_WAIT3\n# undef HAVE_DEV_FD\n#endif\n\n#if defined(__UCLIBC__)|' "$bb/include/platform.h"
fi

# The applets a page can run. Everything else defconfig turns on goes off: a page has no fork, no
# terminal, no socket, no block device, no /proc and no kernel modules, so an applet that needs
# one of those is either dead weight or a lie in its own help text.
#
# The brief's list, and the reasoning for the rest of it, is web/terminal.md: keep what is a
# one-shot program over a tree.
KEEP_APPLETS="
BUSYBOX LS CAT GREP FIND SED AWK SORT UNIQ WC HEAD TAIL CUT TR PASTE DU DF MKDIR RMDIR RM MV CP LN TOUCH
STAT REALPATH READLINK BASENAME DIRNAME SEQ EXPR PRINTF ECHO DATE ENV ID UNAME TAR GZIP GUNZIP ZCAT
SHA256SUM SHA1SUM MD5SUM SHA512SUM CMP DIFF XXD OD HEXDUMP MKTEMP TEE TRUE FALSE YES TEST TEST1
NL FOLD REV TAC PWD STRINGS WHICH UNLINK LINK TRUNCATE COMM EXPAND UNEXPAND SHUF BASE64 BASE32
PRINTENV WHOAMI GROUPS LOGNAME HOSTID BB_ARCH SYNC FSYNC SUM FACTOR UUENCODE UUDECODE SLEEP USLEEP
"

cd "$bb"
make defconfig >/dev/null

# set_config SYMBOL y|n - rewrite one line, and say so if the symbol is not in the file at all.
set_config() {
	if grep -q "^CONFIG_$1=" .config; then
		if [ "$2" = y ]; then
			sed -i "s/^CONFIG_$1=.*/CONFIG_$1=y/" .config
		else
			sed -i "s/^CONFIG_$1=.*/# CONFIG_$1 is not set/" .config
		fi
	elif grep -q "^# CONFIG_$1 is not set$" .config; then
		if [ "$2" = y ]; then
			sed -i "s/^# CONFIG_$1 is not set$/CONFIG_$1=y/" .config
		fi
	fi
}

# A page: static, no MMU, not PIE, no suid, no SELinux, no desktop, no locale, no syslog, and no
# feature that forks (find -exec, tar's compression pipelines) or that only a login session needs.
for s in PIE DESKTOP FEATURE_SUID FEATURE_SUID_CONFIG FEATURE_SYSLOG FEATURE_SYSLOG_INFO \
	LOCALE_SUPPORT SELINUX FEATURE_CLEAN_UP FEATURE_PREFER_APPLETS FEATURE_SH_STANDALONE \
	FEATURE_EDITING FEATURE_TAB_COMPLETION FEATURE_USERNAME_COMPLETION FEATURE_VERBOSE_USAGE \
	FEATURE_MTAB_SUPPORT FEATURE_USE_SENDFILE FEATURE_UTMP FEATURE_WTMP FEATURE_UPTIME_UTMP_SUPPORT \
	FEATURE_SHADOWPASSWDS USE_BB_SHADOW FEATURE_FIND_EXEC FEATURE_FIND_EXEC_PLUS FEATURE_FIND_DELETE \
	FEATURE_SEAMLESS_BZ2 FEATURE_SEAMLESS_GZ FEATURE_SEAMLESS_LZMA FEATURE_SEAMLESS_XZ \
	FEATURE_SEAMLESS_Z FEATURE_TAR_AUTODETECT \
	ASH HUSH SH_IS_ASH SH_IS_HUSH BASH_IS_ASH BASH_IS_HUSH SHELL_ASH SHELL_HUSH; do
	set_config "$s" n
done
for s in STATIC NOMMU FEATURE_TAR_CREATE SH_IS_NONE BASH_IS_NONE SHOW_USAGE; do
	set_config "$s" y
done

# Every applet symbol busybox knows, from the table that also drives the applet list; whatever is
# not in KEEP_APPLETS goes off. The list is read from the source, so an applet added by a future
# busybox cannot quietly stay on.
keep=" $(echo $KEEP_APPLETS) "
for sym in $(awk '/^IF_[A-Z0-9_]+\(/ { s = substr($0, 4); sub(/\(.*/, "", s); print s }' include/applets.h | sort -u); do
	case "$keep" in
	*" $sym "*) set_config "$sym" y ;;
	*) set_config "$sym" n ;;
	esac
done
# Shell features outlive the shell applet, because the 'sh' and 'bash' aliases are a separate
# choice: turn the aliases to "none" above and then take the rest of the family down.
for s in $(grep -E '^CONFIG_(ASH_|HUSH_|SHELL_|SH_IS_|BASH_IS_|FEATURE_SH_)' .config | grep -v '_NONE=' | sed 's/^CONFIG_//; s/=.*//'); do
	set_config "$s" n
done

yes '' | make oldconfig >/dev/null 2>&1

# The banner busybox prints ("BusyBox v1.36.1 (2023-05-19 00:00:00 UTC) multi-call binary") carries
# the moment of the build, which kconfig writes into include/autoconf.h as AUTOCONF_TIMESTAMP.
# It is the one input that is not in the tarball, so it is pinned to the tarball's own release
# date - what SOURCE_DATE_EPOCH does for a build stamp - and two builds of the same tree then
# produce the same bytes. Check: build twice and cmp the two modules.
sed -i 's|^#define AUTOCONF_TIMESTAMP.*|#define AUTOCONF_TIMESTAMP "2023-05-19 00:00:00 UTC"|' include/autoconf.h
grep -q 'AUTOCONF_TIMESTAMP "2023-05-19 00:00:00 UTC"' include/autoconf.h || die "could not pin the build stamp in include/autoconf.h"

# The configuration that resulted is checked, not assumed: every applet this build keeps must be
# on, every one it promised not to build must be off, and the general settings must be what the
# comments above say. A symbol that silently did not take (a typo, or a dependency that forced it
# back on) fails here rather than in a browser.
bad=0
for sym in $KEEP_APPLETS; do
	grep -qx "CONFIG_$sym=y" .config || { say "config: $sym is not set, but this build keeps it"; bad=1; }
done
for sym in ASH HUSH VI LESS MORE CRONTAB CROND INIT LINUXRC SU LOGIN PASSWD SULOGIN \
	XARGS WATCH TIME NICE IONICE NOHUP SETSID CHROOT MOUNT UMOUNT MDEV SYSLOGD KLOGD INETD HTTPD \
	TELNET NC PING WGET IP IFCONFIG ROUTE HALT REBOOT POWEROFF START_STOP_DAEMON FLOCK SETUIDGID \
	CTTYHACK LOADKMAP DUMPKMAP SHOWKEY; do
	grep -qx "# CONFIG_$sym is not set" .config || { say "config: $sym is on, but this build leaves it off"; bad=1; }
done
for sym in STATIC NOMMU SHOW_USAGE; do
	grep -qx "CONFIG_$sym=y" .config || { say "config: $sym is not y"; bad=1; }
done
for sym in PIE DESKTOP FEATURE_SUID SELINUX FEATURE_SYSLOG LOCALE_SUPPORT FEATURE_FIND_EXEC; do
	grep -qx "# CONFIG_$sym is not set" .config || { say "config: $sym is on, and this is not a page setting"; bad=1; }
done
[ "$bad" = 0 ] || die "the .config that resulted is not the one this script describes"
say "config: $(grep -c '=y$' .config) options on, $(grep -c ' is not set$' .config) off"

# ---------------------------------------------------------------- compile

# What the target is. -D_WASI_EMULATED_* turn on the four emulations wasi-libc ships as separate
# archives (signal, getpid, process clocks, mman); SOCK_* are the socket types musl has and
# wasi-libc's <sys/socket.h> does not name; -mllvm -wasm-enable-sjlj is the Setjmp/longjmp the
# compiler implements on the exception-handling proposal, which libsetjmp.a then provides.
cc_flags="--target=wasm32-wasip1 -idirafter $compat/include -include $compat/include/wasi_compat.h"
cc_flags="$cc_flags -D_WASI_EMULATED_SIGNAL -D_WASI_EMULATED_GETPID -D_WASI_EMULATED_PROCESS_CLOCKS"
cc_flags="$cc_flags -D_WASI_EMULATED_MMAN -D_GNU_SOURCE -DSOCK_RAW=3 -DSOCK_RDM=4 -DSOCK_SEQPACKET=5"
cc_flags="$cc_flags -mexception-handling -mllvm -wasm-enable-sjlj"

# busybox's own link step (scripts/trylink) is built for GNU ld: it probes for --sort-section and
# --start-group, wasm-ld has neither, and its search for -lcrypt -lm -lrt then fails. The objects
# are built by this make and linked by hand below, so the link command is overridden to ":" -
# make then stops after the last object and reports a compile error as a compile error.
log=$work/build.log
say "compiling with $(basename "$clang") ($nproc jobs)"
if ! make -j"$nproc" CC="$clang $cc_flags" 'cmd_busybox__=:' busybox_unstripped > "$log" 2>&1; then
	tail -n 40 "$log" >&2
	die "busybox did not compile, so no module was written: the last 40 lines are above"
fi

# ---------------------------------------------------------------- link

say "compiling the wasm32-wasip1 shims"
for c in wasi_stubs mntent_stub; do
	$clang $cc_flags -Oz -c "$compat/$c.c" -o "$work/$c.o" > "$work/$c.log" 2>&1 || {
		tail -n 20 "$work/$c.log" >&2
		die "$c.c did not compile, so no module was written"
	}
done

# Every object busybox built, linked directly rather than through the per-directory lib.a
# archives: an archive is scanned in the order it appears, and wasm-ld has no --start-group to
# rescan one, so the archives would need a fixed order and a repeat pass. Listing the objects
# says nothing about order, and --gc-sections drops what no applet reaches. (busybox's built-in.o
# files are empty placeholders here; its objects live in lib.a.) The kconfig host tools under
# scripts/ are x86-64 and are left out.
objects=$(find "$bb" -path "$bb/scripts" -prune -o -name '*.o' ! -name 'built-in.o' -print | sort | tr '\n' ' ')
module=$work/busybox.wasm
say "linking $module"
# --strip-debug: busybox compiles every object with -g, which is 440 KB of DWARF in this module
# that nothing in a page reads (the same bytes web/tools/build-app.sh refuses to pay for).
if ! $clang --target=wasm32-wasip1 -Oz -mexception-handling -mllvm -wasm-enable-sjlj \
	-static -Wl,--gc-sections -Wl,--strip-debug -o "$module" \
	$objects "$work/wasi_stubs.o" "$work/mntent_stub.o" \
	-lsetjmp -lwasi-emulated-signal -lwasi-emulated-getpid \
	-lwasi-emulated-process-clocks -lwasi-emulated-mman > "$work/link.log" 2>&1; then
	grep -v '^clang: warning:' "$work/link.log" | tail -n 40 >&2
	die "the link failed, so no module was written: the errors are above"
fi
[ -s "$module" ] || die "the link wrote no module"

# ---------------------------------------------------------------- publish

mkdir -p "$out"
mv "$module" "$out/busybox.wasm"
cp .config "$out/busybox.config"

raw=$(stat -c%s "$out/busybox.wasm" 2>/dev/null || stat -f%z "$out/busybox.wasm")
gzipped=$(gzip -9 -c "$out/busybox.wasm" | wc -c | tr -d ' ')
say "busybox $BUSYBOX_VERSION, wasi-sdk $WASI_SDK_VERSION, wasm32-wasip1"
say "$out/busybox.wasm: $raw bytes raw, $gzipped bytes gzipped"
say "check it with: node web/tools/test-busybox.mjs"
