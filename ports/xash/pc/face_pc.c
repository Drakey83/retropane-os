/*
 * face_pc.c - RetroPane's port layer on the PC (R620), linked into each of
 * the port's DLLs: the C library's system calls and <retropane.h> answered
 * through the table LegacySync gives (rp_pc.h), so the X51v's C (the
 * engine, ref_rp, our platform files, the game's client library) runs as
 * it is, compiled for x86-64, to play a recording's demo into its video.
 *
 * Copyright (c) 2026 The RetroPane OS contributors
 * SPDX-License-Identifier: GPL-2.0-or-later
 *
 * Rule 0: the X51v's runner answers these calls from Rust over the
 * device's hardware (hal/cabi); a port to another OS usually swaps the
 * platform files for that OS's. Here the platform files stay the X51v's
 * and only this face changes, so what runs on the PC is what runs on the
 * X51v down to the C library (picolibc, ours, the same settings).
 */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <string.h>
#include <dirent.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>
#include <retropane.h>
#include "rp_pc.h"

static const struct rp_pc_host *host;

/* The DLL's C++ constructors (the MinGW form lld makes: __CTOR_LIST__ is
   -1, the functions, 0), run once the table is here: they may allocate. */
extern void ( *__CTOR_LIST__[] )( void );

static void RP_PC_Constructors( void )
{
	unsigned n = 0, i;

	while( __CTOR_LIST__[n + 1] )
		n++;
	for( i = n; i >= 1; i-- )
		__CTOR_LIST__[i]( );
}

/* Windows' entry for the DLL: nothing until LegacySync attaches it. */
int DllMainCRTStartup( void *instance, unsigned reason, void *reserved )
{
	(void)instance;
	(void)reason;
	(void)reserved;
	return 1;
}

/* LegacySync's first call into a DLL: the table, then the constructors. */
/* The three streams. picolibc names its POSIX ones stdin, stdout and
stderr by a weak alias, which COFF doesn't make: its own references are
weak and would read 0. Defined here, strong, set before anything runs
(the X51v's link makes the same aliases; its streams the same objects). */
extern void *const __posix_stdin, *const __posix_stdout, *const __posix_stderr;
void *stdin, *stdout, *stderr;

int rp_pc_attach( const struct rp_pc_host *h )
{
	if( !h || h->version != RP_PC_VERSION || h->size != sizeof( *h ))
		return -1;
	host = h;
	stdin = __posix_stdin;
	stdout = __posix_stdout;
	stderr = __posix_stderr;
	RP_PC_Constructors( );
	return 0;
}

static int RP_PC_Fail( int err )
{
	errno = err ? err : EIO;
	return -1;
}

/* The current folder, as the X51v keeps it (ports/sys sys.rs `chdir`):
a relative name starts there, a slash at the root. */
static char rp_pc_cwd[256] = "/";

/* `path` as the host's table takes it: from the root. NULL if too long. */
static const char *RP_PC_Full( const char *path, char *buf, size_t size )
{
	size_t len = 0;
	const char *p = path;

	if( !path )
		return NULL;
	if( *path != '/' && *path != '\\' )
	{
		len = strlen( rp_pc_cwd );
		if( len == 1 )
			len = 0; /* the root: "/" */
		if( len >= size )
			return NULL;
		memcpy( buf, rp_pc_cwd, len );
	}
	while( *p )
	{
		const char *end;
		size_t n;

		while( *p == '/' || *p == '\\' )
			p++;
		end = p;
		while( *end && *end != '/' && *end != '\\' )
			end++;
		n = (size_t)( end - p );
		if( n && !( n == 1 && *p == '.' ))
		{
			if( len + 1 + n >= size )
				return NULL;
			buf[len] = '/';
			memcpy( buf + len + 1, p, n );
			len += 1 + n;
		}
		p = end;
	}
	if( !len )
		buf[len++] = '/';
	buf[len] = 0;
	return buf;
}

#define RP_PC_FULL( name, path ) 	char name##_buf[512]; 	const char *name = RP_PC_Full( path, name##_buf, sizeof( name##_buf )); 	if( !name ) 		return RP_PC_Fail( ENAMETOOLONG )

char *getcwd( char *buf, size_t size )
{
	size_t n = strlen( rp_pc_cwd ) + 1;

	if( !buf || size < n )
	{
		errno = ERANGE;
		return NULL;
	}
	memcpy( buf, rp_pc_cwd, n );
	return buf;
}

int chdir( const char *path )
{
	char buf[sizeof( rp_pc_cwd )];
	int  kind = 0;
	int64_t size, mtime;

	if( !RP_PC_Full( path, buf, sizeof( buf )))
		return RP_PC_Fail( ENAMETOOLONG );
	if( host->stat( host->ctx, buf, &kind, &size, &mtime ) < 0 || kind != RP_PC_DIR )
		return RP_PC_Fail( ENOENT );
	memcpy( rp_pc_cwd, buf, strlen( buf ) + 1 );
	return 0;
}


/* the program's end: back to rp_pc_run (engine.dll), never the process's */
static void *rp_pc_jump[5];
static int   rp_pc_code, rp_pc_running;

/* the engine's (sys_rp.c); the other DLLs have none and are never run */
int rp_module_main( int argc, char **argv ) __attribute__(( weak ));

int rp_pc_run( const struct rp_pc_host *h, int argc, char **argv )
{
	if( !rp_module_main || rp_pc_attach( h ))
		return -1;
	rp_pc_running = 1;
	if( __builtin_setjmp( rp_pc_jump ) == 0 )
		rp_pc_code = rp_module_main( argc, argv );
	rp_pc_running = 0;
	return rp_pc_code;
}

void _exit( int code )
{
	rp_pc_code = code;
	if( rp_pc_running )
		__builtin_longjmp( rp_pc_jump, 1 );
	for( ;; )
		;
}

/* Windows x64's stack probe, which the compiler calls before a frame over
   4 KiB: each page touched in order, so the guard page grows the stack
   (compiler-rt's ___chkstk_ms, the same steps). */
__asm__(
	".text\n"
	".globl ___chkstk_ms\n"
	"___chkstk_ms:\n"
	"\tpushq %rcx\n"
	"\tpushq %rax\n"
	"\tcmpq $0x1000, %rax\n"
	"\tleaq 24(%rsp), %rcx\n"
	"\tjb 1f\n"
	"2:\n"
	"\tsubq $0x1000, %rcx\n"
	"\ttestq %rcx, (%rcx)\n"
	"\tsubq $0x1000, %rax\n"
	"\tcmpq $0x1000, %rax\n"
	"\tja 2b\n"
	"1:\n"
	"\tsubq %rax, %rcx\n"
	"\ttestq %rcx, (%rcx)\n"
	"\tpopq %rax\n"
	"\tpopq %rcx\n"
	"\tret\n" );

/* -- the C library's system calls -- */

ssize_t write( int fd, const void *buf, size_t n )
{
	int err = 0;
	int64_t r = host->write( host->ctx, fd, buf, n, &err );

	return r < 0 ? RP_PC_Fail( err ) : (ssize_t)r;
}

ssize_t read( int fd, void *buf, size_t n )
{
	int err = 0;
	int64_t r = host->read( host->ctx, fd, buf, n, &err );

	return r < 0 ? RP_PC_Fail( err ) : (ssize_t)r;
}

int open( const char *name, int flags, ... )
{
	uint32_t f = 0;
	int err = 0, r;
	RP_PC_FULL( path, name );

	switch( flags & O_ACCMODE )
	{
	case O_RDONLY: f = RP_PC_READ; break;
	case O_WRONLY: f = RP_PC_WRITE; break;
	default: f = RP_PC_READ | RP_PC_WRITE; break;
	}
	if( flags & O_CREAT ) f |= RP_PC_CREATE;
	if( flags & O_TRUNC ) f |= RP_PC_TRUNC;
	if( flags & O_APPEND ) f |= RP_PC_APPEND;
	r = host->open( host->ctx, path, f, &err );
	return r < 0 ? RP_PC_Fail( err ) : r;
}

int close( int fd )
{
	int err = 0;

	return host->close( host->ctx, fd, &err ) < 0 ? RP_PC_Fail( err ) : 0;
}

off_t lseek( int fd, off_t by, int whence )
{
	int err = 0;
	int64_t r = host->seek( host->ctx, fd, by, whence, &err );

	return r < 0 ? RP_PC_Fail( err ) : (off_t)r;
}

int stat( const char *name, struct stat *st )
{
	int     kind = RP_PC_NONE;
	int64_t size = 0, mtime = 0;
	RP_PC_FULL( path, name );

	if( host->stat( host->ctx, path, &kind, &size, &mtime ) < 0 || kind == RP_PC_NONE )
		return RP_PC_Fail( ENOENT );
	memset( st, 0, sizeof( *st ));
	st->st_mode = ( kind == RP_PC_DIR ? S_IFDIR : S_IFREG ) | 0666;
	st->st_nlink = 1;
	st->st_size = size;
	st->st_mtime = mtime;
	st->st_atime = mtime;
	st->st_ctime = mtime;
	return 0;
}

int fstat( int fd, struct stat *st )
{
	int     err = 0;
	int64_t at = host->seek( host->ctx, fd, 0, SEEK_CUR, &err ), end;

	if( at < 0 )
		return RP_PC_Fail( err );
	end = host->seek( host->ctx, fd, 0, SEEK_END, &err );
	host->seek( host->ctx, fd, at, SEEK_SET, &err );
	memset( st, 0, sizeof( *st ));
	st->st_mode = S_IFREG | 0666;
	st->st_size = end < 0 ? 0 : end;
	return 0;
}

int unlink( const char *name )
{
	int err = 0;
	RP_PC_FULL( path, name );

	return host->remove( host->ctx, path, &err ) < 0 ? RP_PC_Fail( err ) : 0;
}

int mkdir( const char *name, mode_t mode )
{
	int err = 0;
	RP_PC_FULL( path, name );

	(void)mode;
	return host->mkdir( host->ctx, path, &err ) < 0 ? RP_PC_Fail( err ) : 0;
}

int rename( const char *from_name, const char *to_name )
{
	int err = 0;
	RP_PC_FULL( from, from_name );
	RP_PC_FULL( to, to_name );

	return host->rename( host->ctx, from, to, &err ) < 0 ? RP_PC_Fail( err ) : 0;
}

/* Folders open at once: the engine walks its read-only tree one folder at
a time (each closed before the next), so a few are plenty; a slot is free
again at closedir. */
static DIR rp_pc_dirs[8];
static int rp_pc_dir_used[8];

DIR *opendir( const char *path )
{
	DIR *dirs = rp_pc_dirs;
	int *used = rp_pc_dir_used;
	int err = 0, h, i;

	for( i = 0; i < 8 && used[i]; i++ )
		;
	if( i == 8 )
	{
		errno = EMFILE;
		return NULL;
	}
	char buf[512];
	const char *full = RP_PC_Full( path, buf, sizeof( buf ));

	if( !full )
	{
		errno = ENAMETOOLONG;
		return NULL;
	}
	h = host->dir_open( host->ctx, full, &err );
	if( h < 0 )
	{
		RP_PC_Fail( err );
		return NULL;
	}
	used[i] = 1;
	memset( &dirs[i], 0, sizeof( dirs[i] ));
	dirs[i].fd = h;
	return &dirs[i];
}

struct dirent *readdir( DIR *d )
{
	int is_dir = 0;

	if( !d || host->dir_next( host->ctx, d->fd, d->dirent.d_name, sizeof( d->dirent.d_name ), &is_dir ) != 1 )
		return NULL;
	d->dirent.d_type = is_dir ? DT_DIR : DT_REG;
	d->dirent.d_ino = 1;
	return &d->dirent;
}

int closedir( DIR *d )
{
	if( d )
	{
		host->dir_close( host->ctx, d->fd );
		memset( d, 0, sizeof( *d ));
		if( d >= rp_pc_dirs && d < rp_pc_dirs + 8 )
			rp_pc_dir_used[d - rp_pc_dirs] = 0;
	}
	return 0;
}

int dup( int fd )
{
	return fd;
}

int fsync( int fd )
{
	(void)fd;
	return 0;
}

int execve( const char *path, char *const argv[], char *const envp[] )
{
	(void)path;
	(void)argv;
	(void)envp;
	return RP_PC_Fail( ENOSYS );
}

int raise( int sig )
{
	(void)sig;
	_exit( 128 + sig );
}

/* The heap: one block from LegacySync, handed out as sbrk does. */
#define RP_PC_HEAP ( (size_t)256 << 20 )
static char  *rp_pc_heap;
static size_t rp_pc_used;

void *sbrk( ptrdiff_t by )
{
	char *at;

	if( !rp_pc_heap )
	{
		rp_pc_heap = host->heap( host->ctx, RP_PC_HEAP );
		if( !rp_pc_heap )
		{
			errno = ENOMEM;
			return (void *)-1;
		}
	}
	if( by < 0 ? (size_t)-by > rp_pc_used : (size_t)by > RP_PC_HEAP - rp_pc_used )
	{
		errno = ENOMEM;
		return (void *)-1;
	}
	at = rp_pc_heap + rp_pc_used;
	rp_pc_used += by;
	return at;
}

int gettimeofday( struct timeval *tv, void *tz )
{
	uint64_t us = host->time_us( host->ctx );

	(void)tz;
	if( tv )
	{
		tv->tv_sec = (time_t)( us / 1000000u );
		tv->tv_usec = (suseconds_t)( us % 1000000u );
	}
	return 0;
}

int clock_gettime( clockid_t clock, struct timespec *ts )
{
	uint64_t us = host->time_us( host->ctx );

	(void)clock;
	ts->tv_sec = (time_t)( us / 1000000u );
	ts->tv_nsec = (long)( us % 1000000u ) * 1000;
	return 0;
}

/* -- <retropane.h> -- */

void *rp_big_alloc( size_t size )
{
	(void)size;
	return NULL;
}

int rp_big_free( void *p )
{
	(void)p;
	return 0;
}

size_t rp_big_size( const void *p )
{
	(void)p;
	return 0;
}

uint64_t rp_time_us( void )
{
	return host->time_us( host->ctx );
}

uint64_t rp_clock_us( void )
{
	return host->time_us( host->ctx );
}

uint32_t rp_clock_calls( int which )
{
	(void)which;
	return 0;
}

void rp_code_hint( int hot )
{
	(void)hot;
}

int rp_input_open( int turn )
{
	return host->input_open( host->ctx, turn );
}

int rp_input_poll( struct rp_event *ev )
{
	return host->input_poll( host->ctx, ev );
}

int rp_pad_read( struct rp_pad *out )
{
	/* R925: a recording's game plays its demo on the PC, no controller */
	(void)out;
	return 0;
}

int rp_gfx_open( struct rp_gfx *g )
{
	return host->gfx_open( host->ctx, g ) < 0 ? RP_PC_Fail( ENODEV ) : 0;
}

int rp_gfx_frame_parts( const struct rp_gfx_part *parts, size_t n )
{
	int err = 0;

	return host->gfx_frame( host->ctx, parts, n, &err ) < 0 ? RP_PC_Fail( err ) : 0;
}

int rp_gfx_frame( const uint32_t *words, size_t count )
{
	struct rp_gfx_part p;

	p.words = words;
	p.count = count;
	return rp_gfx_frame_parts( &p, 1 );
}

int rp_gfx_wait( void )
{
	return host->gfx_wait( host->ctx );
}

int rp_gfx_close( void )
{
	return host->gfx_close( host->ctx );
}

int rp_gfx_quiet( int hold )
{
	(void)hold;
	return 1;
}

/* the picture's step the game asked for (rp_gfx_look), read by the PC
   player at each frame (its export): the screen's curve, as the runner
   writes it into the 2700G's gamma (R620) */
volatile int rp_pc_look = 4;

int rp_gfx_look( int level )
{
	if( level < 0 || level > 8 )
		return 0;
	rp_pc_look = level;
	return 1;
}

/* R620: the game's sound goes to the player, which keeps it for the
   video under the frames it goes with (the owner: "i want the screen
   capture to capture the audio too") */
int rp_snd_open( uint32_t rate, int channels )
{
	int err = 0;

	if( host->snd_open( host->ctx, rate, channels, &err ) != 0 )
		return RP_PC_Fail( err ? err : EINVAL );
	return 0;
}

/* the player's answer (a tape's: the device's own, R624); a second's
   worth where it has none */
int rp_snd_room( void )
{
	return host->snd_room ? host->snd_room( host->ctx ) : 48000;
}

int rp_snd_write( const int16_t *samples, size_t count )
{
	int took = host->snd_write( host->ctx, samples, count );

	return took < 0 ? RP_PC_Fail( EBADF ) : took;
}

int64_t rp_snd_played( void )
{
	return host->snd_played( host->ctx );
}

int rp_snd_close( void )
{
	return host->snd_close( host->ctx );
}

/* R912: a video's sound is the game's whole mix (the device's test
   level was the player's, not the recording's) */
int rp_snd_test_gain( void )
{
	return 32767;
}

void *rp_module_load( const char *name )
{
	return host->module_load( host->ctx, name );
}

int rp_module_free( void *module )
{
	return host->module_free( host->ctx, module );
}

void *rp_module_find( void *module, const char *name )
{
	return host->module_find( host->ctx, module, name );
}

const char *rp_module_name( void *module, const void *function )
{
	return host->module_name( host->ctx, module, function );
}

const char *rp_module_error( void )
{
	return host->module_error( host->ctx );
}

/* setjmp and longjmp for a Windows x64 process (machine/setjmp.h here):
the registers its ABI keeps across a call, the stack and the return, the
SSE and x87 control words, xmm6-xmm15. */
__asm__(
	".text\n"
	".globl setjmp\n"
	"setjmp:\n"
	"movq %rbx, 0(%rcx)\n"
	"movq %rbp, 8(%rcx)\n"
	"movq %rdi, 16(%rcx)\n"
	"movq %rsi, 24(%rcx)\n"
	"movq %r12, 32(%rcx)\n"
	"movq %r13, 40(%rcx)\n"
	"movq %r14, 48(%rcx)\n"
	"movq %r15, 56(%rcx)\n"
	"leaq 8(%rsp), %rdx\n"
	"movq %rdx, 64(%rcx)\n"
	"movq (%rsp), %rdx\n"
	"movq %rdx, 72(%rcx)\n"
	"stmxcsr 80(%rcx)\n"
	"fnstcw 84(%rcx)\n"
	"movdqu %xmm6, 96(%rcx)\n"
	"movdqu %xmm7, 112(%rcx)\n"
	"movdqu %xmm8, 128(%rcx)\n"
	"movdqu %xmm9, 144(%rcx)\n"
	"movdqu %xmm10, 160(%rcx)\n"
	"movdqu %xmm11, 176(%rcx)\n"
	"movdqu %xmm12, 192(%rcx)\n"
	"movdqu %xmm13, 208(%rcx)\n"
	"movdqu %xmm14, 224(%rcx)\n"
	"movdqu %xmm15, 240(%rcx)\n"
	"xorl %eax, %eax\n"
	"ret\n"
	".globl longjmp\n"
	"longjmp:\n"
	"movl %edx, %eax\n"
	"testl %eax, %eax\n"
	"jnz 1f\n"
	"movl $1, %eax\n"
	"1:\n"
	"movq 0(%rcx), %rbx\n"
	"movq 8(%rcx), %rbp\n"
	"movq 16(%rcx), %rdi\n"
	"movq 24(%rcx), %rsi\n"
	"movq 32(%rcx), %r12\n"
	"movq 40(%rcx), %r13\n"
	"movq 48(%rcx), %r14\n"
	"movq 56(%rcx), %r15\n"
	"ldmxcsr 80(%rcx)\n"
	"fldcw 84(%rcx)\n"
	"movdqu 96(%rcx), %xmm6\n"
	"movdqu 112(%rcx), %xmm7\n"
	"movdqu 128(%rcx), %xmm8\n"
	"movdqu 144(%rcx), %xmm9\n"
	"movdqu 160(%rcx), %xmm10\n"
	"movdqu 176(%rcx), %xmm11\n"
	"movdqu 192(%rcx), %xmm12\n"
	"movdqu 208(%rcx), %xmm13\n"
	"movdqu 224(%rcx), %xmm14\n"
	"movdqu 240(%rcx), %xmm15\n"
	"movq 64(%rcx), %rsp\n"
	"jmpq *72(%rcx)\n" );

/* The X51v's dot product (rp_fdot.h): its own C reference, the same bits
on SSE (IEEE single, round to nearest even, no fused multiply-add). */
float rp_fdot3_asm( const float *a, const float *b )
{
#pragma STDC FP_CONTRACT OFF
	return ( a[0] * b[0] + a[1] * b[1] ) + a[2] * b[2];
}
