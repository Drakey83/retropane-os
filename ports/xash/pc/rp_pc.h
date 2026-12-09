/*
 * rp_pc.h - RetroPane's port layer on the PC (R620): what LegacySync hands
 * each of the port's DLLs so the X51v's C runs unchanged on the PC (the
 * game's demo played into a recording's video).
 *
 * Copyright (c) 2026 The RetroPane OS contributors
 * SPDX-License-Identifier: GPL-2.0-or-later
 *
 * On the X51v the runner answers the port layer's calls (<retropane.h>,
 * the C library's system calls). On the PC each DLL carries face_pc.c,
 * which answers the same calls through this table, filled in by
 * LegacySync (pc/legacysync/src/game). Every function takes the table's
 * own `ctx` first. Paths are the port's own ("/Ports/valve/..."): LegacySync
 * maps them to folders on the PC. The layout is mirrored in Rust: change
 * both together (RP_PC_VERSION).
 */
#ifndef RP_PC_H
#define RP_PC_H

#include <stddef.h>
#include <stdint.h>

#define RP_PC_VERSION 3u

/* open()'s flags as the table takes them (not picolibc's own values) */
#define RP_PC_READ   1u
#define RP_PC_WRITE  2u
#define RP_PC_CREATE 4u
#define RP_PC_TRUNC  8u
#define RP_PC_APPEND 16u

/* stat's kinds */
#define RP_PC_NONE 0
#define RP_PC_FILE 1
#define RP_PC_DIR  2

struct rp_event;
struct rp_gfx;
struct rp_gfx_part;

struct rp_pc_host {
	uint32_t version;   /* RP_PC_VERSION */
	uint32_t size;      /* sizeof( struct rp_pc_host ) */
	void    *ctx;

	/* files: -1 on a failure, with *err the errno value */
	int64_t ( *write )( void *ctx, int fd, const void *buf, size_t n, int *err );
	int64_t ( *read )( void *ctx, int fd, void *buf, size_t n, int *err );
	int     ( *open )( void *ctx, const char *path, uint32_t flags, int *err );
	int     ( *close )( void *ctx, int fd, int *err );
	int64_t ( *seek )( void *ctx, int fd, int64_t by, int whence, int *err );
	int     ( *stat )( void *ctx, const char *path, int *kind, int64_t *size, int64_t *mtime );
	int     ( *remove )( void *ctx, const char *path, int *err );
	int     ( *mkdir )( void *ctx, const char *path, int *err );
	int     ( *rename )( void *ctx, const char *from, const char *to, int *err );
	/* a folder's listing: a handle >= 0; next 1 with the name, 0 at the end */
	int     ( *dir_open )( void *ctx, const char *path, int *err );
	int     ( *dir_next )( void *ctx, int dir, char *name, size_t cap, int *is_dir );
	void    ( *dir_close )( void *ctx, int dir );

	/* memory: `bytes` of zeroed memory for the DLL's heap (its sbrk), once */
	void   *( *heap )( void *ctx, size_t bytes );

	/* the clock, microseconds from the run's start */
	uint64_t ( *time_us )( void *ctx );

	/* <retropane.h>'s own, as there */
	int ( *input_open )( void *ctx, int turn );
	int ( *input_poll )( void *ctx, struct rp_event *ev );
	int ( *gfx_open )( void *ctx, struct rp_gfx *g );
	int ( *gfx_frame )( void *ctx, const struct rp_gfx_part *parts, size_t n, int *err );
	int ( *gfx_wait )( void *ctx );
	int ( *gfx_close )( void *ctx );
	void *( *module_load )( void *ctx, const char *name );
	int ( *module_free )( void *ctx, void *module );
	void *( *module_find )( void *ctx, void *module, const char *name );
	const char *( *module_name )( void *ctx, void *module, const void *function );
	const char *( *module_error )( void *ctx );

	/* version 2 (R620): the game's sound, <retropane.h>'s rp_snd_* as
	   there. The player's clock of the sound (`snd_played`) is the
	   video's: it moves 1/30 s of sound at each frame kept, so what the
	   engine mixed lands under the frame it goes with. */
	int ( *snd_open )( void *ctx, uint32_t rate, int channels, int *err );
	int ( *snd_write )( void *ctx, const int16_t *samples, size_t count );
	int64_t ( *snd_played )( void *ctx );
	int ( *snd_close )( void *ctx );

	/* version 3 (R624): the sound's room, so a replay from a tape gives
	   the device's own answers (rp_snd_room) */
	int ( *snd_room )( void *ctx );
};

#endif /* RP_PC_H */
