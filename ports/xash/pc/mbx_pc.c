/*
 * mbx_pc.c - the 2700G's tile accelerator and 3D core on the PC (R620):
 * our QEMU fork's model of them (hw/display/intel-2700g.c at the pinned
 * release, its two pieces taken by the build into mbx_ta_types.inc and
 * mbx_3d.inc), as a library LegacySync drives with the X51v's own feed
 * code, so a recording's game is drawn into its video as the emulator
 * draws it, at the PC's speed.
 *
 * Copyright (c) 2026 The RetroPane OS contributors
 * SPDX-License-Identifier: GPL-2.0-or-later
 */
#include <stdarg.h>
#include <stdio.h>
#include "mbx_pc.h"

/* one tile's buffer, the 3D core's g_new( M3Tile, 1 ) a render */
static uint64_t rp_2700g_tile_buf[( 1u << 20 ) / 8];
#define g_new( t, n ) ( (t *)(void *)rp_2700g_tile_buf )
#define g_free( p ) ( (void)( p ))

typedef struct Intel2700GState Intel2700GState;

#include "mbx_ta_types.inc"

/* the fields of the device's state the 3D section reads, by its names */
struct Intel2700GState {
	MemoryRegion vram;
	uint32_t     regs[NREGS];
	qemu_irq     irq;
	uint32_t     mbx[0x1000 / 4];
	int64_t      m3_done_ns;
	int64_t      m3_ready_ns;
	bool         m3_pm_set;
	bool         m3_hung;
	bool         m3_hang_needs_clock;
	bool         m3_clock_cycled;
	QEMUTimer   *m3_timer;
	TAState      ta;
	bool         rect, rows, repoint, video_rgb;
};

/* the display's interrupt level: no display here */
static void i2700g_irq_update( Intel2700GState *s )
{
	(void)s;
}

#include "mbx_3d.inc"

static Intel2700GState rp_2700g;
static uint8_t         rp_2700g_ram[INTEL_2700G_VRAM_SIZE];
static GArray          rp_2700g_verts;
static uint32_t        rp_2700g_head[TA_TILES], rp_2700g_tail[TA_TILES], rp_2700g_block[TA_TILES];
static int64_t         rp_2700g_clock;
static void ( *rp_2700g_say )( const char *line );

void rp_2700g_log( const char *fmt, ... )
{
	char    line[256];
	va_list ap;

	va_start( ap, fmt );
	vsnprintf( line, sizeof( line ), fmt, ap );
	va_end( ap );
	if( rp_2700g_say )
		rp_2700g_say( line );
}

int64_t rp_2700g_now( void )
{
	return rp_2700g_clock;
}

/* The model as the device's reset leaves it, its findings on (as the
   emulator's defaults); `say` takes its log lines. Its local memory. */
uint8_t *rp_2700g_start( void ( *say )( const char *line ))
{
	Intel2700GState *s = &rp_2700g;

	memset( s, 0, sizeof( *s ));
	memset( rp_2700g_ram, 0, sizeof( rp_2700g_ram ));
	rp_2700g_say = say;
	s->vram.ram = rp_2700g_ram;
	s->ta.verts = &rp_2700g_verts;
	s->ta.verts->len = 0;
	s->ta.verts->elt = sizeof( TAVert );
	s->ta.head = rp_2700g_head;
	s->ta.tail = rp_2700g_tail;
	s->ta.block = rp_2700g_block;
	s->rect = s->rows = s->repoint = s->video_rgb = true;
	s->m3_done_ns = s->m3_ready_ns = M3_NONE;
	s->ta.done_ns = M3_NONE;
	rp_2700g_clock = 0;
	return rp_2700g_ram;
}

/* The clock moved on by `ns` (a render or a scene end takes its time). */
void rp_2700g_advance( int64_t ns )
{
	rp_2700g_clock += ns;
}

/* A write at `addr` in the register window, as the device's own
   (intel-2700g.c's i2700g_write for the parts the 3D path uses). */
void rp_2700g_write( uint32_t addr, uint32_t val )
{
	Intel2700GState *s = &rp_2700g;

	if( addr >= MBX_BASE && addr < MBX_BASE + MBX_SIZE )
	{
		hwaddr off = addr - MBX_BASE;

		if( off == MBX_CLEAR )
		{
			m3_tick( s );
			s->mbx[MBX_STATUS / 4] &= ~val;
		}
		else if( off != MBX_ID && off != MBX_REV && off != MBX_STATUS )
		{
			s->mbx[off / 4] = val;
			m3_write( s, off, val );
		}
		return;
	}
	if( addr >= TA_PORT && addr < TA_PORT + TA_PORT_SIZE )
	{
		ta_word( s, val );
		return;
	}
	if( addr >= TA_END_PORT && addr < TA_END_PORT + TA_PORT_SIZE )
	{
		ta_end( s );
		return;
	}
	if( addr == R_MBXCLK && ( val & 3 ) != 2 && s->m3_hung )
		s->m3_clock_cycled = true;
	if( addr < sizeof( s->regs ))
		s->regs[addr / 4] = val;
}

/* A read at `addr`, as i2700g_read for the 3D path's registers. */
uint32_t rp_2700g_read( uint32_t addr )
{
	Intel2700GState *s = &rp_2700g;

	if( addr >= MBX_BASE && addr < MBX_BASE + MBX_SIZE )
	{
		hwaddr off = addr - MBX_BASE;

		if( off == MBX_STATUS )
		{
			m3_tick( s );
			return s->mbx[off / 4] & ~0x40FF0000u;
		}
		return off >= 0xFE0 ? 0 : s->mbx[off / 4];
	}
	return addr < sizeof( s->regs ) ? s->regs[addr / 4] : 0;
}

/* A DLL's entry: nothing to set up (rp_2700g_start does it). */
int __stdcall DllMainCRTStartup( void *module, unsigned reason, void *reserved )
{
	(void)module;
	(void)reason;
	(void)reserved;
	return 1;
}
