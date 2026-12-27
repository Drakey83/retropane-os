/*
 * mbx_pc.h - what the 2700G model's 3D section (our QEMU fork's
 * hw/display/intel-2700g.c, taken at the pinned release by the build:
 * xtask/src/xashpc.rs) asks of QEMU, answered for the PC (R620): the same
 * tile accelerator and 3D core code, outside the emulator, drawing the
 * game's frames into LegacySync's video.
 *
 * Copyright (c) 2026 The RetroPane OS contributors
 * SPDX-License-Identifier: GPL-2.0-or-later
 */
#ifndef MBX_PC_H
#define MBX_PC_H

#include <limits.h>
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

typedef uint64_t hwaddr;

#define TRUE  1
#define FALSE 0
#define MIN( a, b ) ( ( a ) < ( b ) ? ( a ) : ( b ))
#define MAX( a, b ) ( ( a ) > ( b ) ? ( a ) : ( b ))
#define DIV_ROUND_UP( n, d ) ( ( ( n ) + ( d ) - 1 ) / ( d ))
#define KiB ( 1024 )
#define MiB ( 1024 * 1024 )
#define SCALE_US 1000
#define INTEL_2700G_VRAM_SIZE ( 16 * 1024 * 1024 )

/* the device file's own constants the 3D section names */
#define NREGS        ( 0x4000 / 4 )
#define R_MINTENABLE 0x0018
#define MBX_BASE     0x4000
#define MBX_SIZE     0x1000
#define MBX_RESET    0x080
#define MBX_STATUS   0x12C
#define MBX_ENABLE   0x130
#define MBX_CLEAR    0x134
#define MBX_ID       0xF00
#define MBX_REV      0xF10

/* the log: the model's own words (a refused scene says why), to LegacySync */
#define LOG_GUEST_ERROR 1
#define LOG_UNIMP       2
void rp_2700g_log( const char *fmt, ... );
#define qemu_log_mask( mask, ... ) rp_2700g_log( __VA_ARGS__ )

/* the virtual clock: LegacySync's, moved on as the model is driven */
#define QEMU_CLOCK_VIRTUAL 0
int64_t rp_2700g_now( void );
#define qemu_clock_get_ns( clock ) rp_2700g_now( )
typedef struct QEMUTimer QEMUTimer;
#define timer_mod( t, when ) ( (void)( t ), (void)( when ))
typedef void *qemu_irq;
#define qemu_set_irq( irq, level ) ( (void)( irq ), (void)( level ))

static inline uint32_t ldl_le_p( const void *p )
{
	uint32_t v;

	memcpy( &v, p, 4 );
	return v;
}

static inline void stl_le_p( void *p, uint32_t v )
{
	memcpy( p, &v, 4 );
}

static inline void stw_le_p( void *p, uint16_t v )
{
	memcpy( p, &v, 2 );
}

/* the 16 MiB of local memory */
typedef struct MemoryRegion {
	uint8_t *ram;
} MemoryRegion;
#define memory_region_get_ram_ptr( mr ) ( ( mr )->ram )
#define memory_region_set_dirty( mr, at, n ) ( (void)( mr ))

/* GLib's growing array, as the tile accelerator uses it (one primitive's
   corners: ref_rp's at most 255), fixed in size */
#define RP_GARRAY_MAX 4096
typedef struct GArray {
	unsigned len;
	unsigned elt;
	uint8_t  data[RP_GARRAY_MAX * 36];
} GArray;
#define g_array_set_size( a, n ) ( ( a )->len = ( n ) <= RP_GARRAY_MAX ? ( n ) : RP_GARRAY_MAX )
#define g_array_append_val( a, v ) \
	( ( a )->len < RP_GARRAY_MAX ? (void)memcpy( ( a )->data + ( a )->len++ * sizeof( v ), &( v ), sizeof( v )) : (void)0 )
#define g_array_index( a, t, i ) ( ( (t *)( void *)( a )->data )[( i )] )

#endif /* MBX_PC_H */
