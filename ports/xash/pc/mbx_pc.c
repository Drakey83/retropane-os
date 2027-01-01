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

/* the reader of a texel: packed pictures here, the rest the model's own
   (its function, renamed by the build) */
static uint32_t m3_texel( Intel2700GState *s, const uint32_t tex[3],
	uint32_t level, uint32_t x, uint32_t y );

#include "mbx_3d.inc"

/* blocks across a packed picture `side` texels wide: two at least */
static uint32_t rp_blocks( uint32_t side, uint32_t wide )
{
	return side < 2 * wide ? 2 : side / wide;
}

/* a block's colour of its first picture or its second: red, green and blue
   of 31, alpha of 15 (as personality/ce/gles unpack.rs `colour`) */
static void rp_colour( uint32_t word, int second, uint32_t c[4] )
{
	uint32_t v = second ? word >> 16 : word;
	uint32_t b;

	if( v & 0x8000 )
	{
		b = v & 31;
		c[0] = v >> 10 & 31;
		c[1] = v >> 5 & 31;
		c[2] = second ? b : ( b >> 1 << 1 | b >> 4 );
		c[3] = 15;
		return;
	}
	b = v & 15;
	c[0] = ( v >> 8 & 15 ) << 1 | ( v >> 11 & 1 );
	c[1] = ( v >> 4 & 15 ) << 1 | ( v >> 7 & 1 );
	c[2] = second ? ( b << 1 | b >> 3 ) : ( b >> 1 << 2 | b >> 2 );
	c[3] = ( v >> 12 & 7 ) << 1;
}

/* A packed picture at `base`: `n` blocks across, `down` down, each `wide`
   texels wide and four high. */
typedef struct
{
	Intel2700GState *s;
	uint32_t base, n, down, wide;
} RpPacked;

static uint32_t rp_block( const RpPacked *p, uint32_t bx, uint32_t by )
{
	int bu = 0, bv = 0;

	while( 1u << bu < p->n )
		bu++;
	while( 1u << bv < p->down )
		bv++;
	return p->base + 8 * m3_twiddle_rect( bx & ( p->n - 1 ), by & ( p->down - 1 ), bu, bv );
}

/* How far a texel lies between the two pictures, of 8; one of the kind with
   two bits a texel that has none of its own: -1, `*ways` which of its
   neighbours say (1 beside, 2 above and below, 3 all four). */
static int rp_far( const RpPacked *p, uint32_t x, uint32_t y, int *ways )
{
	static const int steps[4] = { 0, 3, 5, 8 };
	uint32_t at = rp_block( p, x / p->wide, y / 4 );
	uint32_t says = m3_word( p->s, at ), mode = m3_word( p->s, at + 4 ) & 1;
	uint32_t k = y % 4 * p->wide + x % p->wide;

	if( !mode )
		return ( says >> k & 1 ) ? 8 : 0;
	*ways = 3;
	if( says & 1 )
	{
		*ways = ( says >> 20 & 1 ) ? 2 : 1;
		says = ( says & ~( 1u << 20 )) | ( says >> 21 & 1 ) << 20;
	}
	says = ( says & ~1u ) | ( says >> 1 & 1 );
	if(( x ^ y ) & 1 )
		return -1;
	return steps[says >> ( k / 2 * 2 ) & 3];
}

/* Iterate: the emulator's model gives a packed picture one colour a block
   and looks for its smaller pictures where unpacked ones would lie; the
   usual decoder unpacks each picture whole as it is loaded, but a recording
   has the chip's memory, not the loads. So the texel asked for is worked
   out of the four blocks round it, as the chip does. */
static uint32_t m3_texel( Intel2700GState *s, const uint32_t tex[3],
	uint32_t level, uint32_t x, uint32_t y )
{
	uint32_t format = tex[0] >> 13 & 0x1F;
	uint32_t side = 8u << ( tex[0] >> 24 & 15 );
	uint32_t wide = format == 28 ? 4 : 8;
	uint32_t k, i, gx, gy, fx, fy, colours, far = 0, out[4];
	uint32_t first[4] = { 0 }, second[4] = { 0 };
	int      clear = 0;
	RpPacked p;

	if( format != 28 && format != 16 )
		return m3_texel_plain( s, tex, level, x, y );

	p.s = s;
	p.wide = wide;
	p.base = ( tex[1] & 0x01FFFFFF ) << 7;
	for( k = 0; k < level; k++ )
	{
		p.base += rp_blocks( side >> k, wide ) * rp_blocks( side >> k, 4 ) * 8;
	}
	side >>= level;
	p.n = rp_blocks( side, wide );
	p.down = rp_blocks( side, 4 );

	gx = x + wide * p.n - wide / 2;
	gy = y + 4 * p.down - 2;
	fx = gx % wide;
	fy = gy % 4;
	for( i = 0; i < 4; i++ )
	{
		uint32_t dx = i & 1, dy = i >> 1;
		uint32_t much = ( dx ? fx : wide - fx ) * ( dy ? fy : 4 - fy );
		uint32_t c = m3_word( s, rp_block( &p, gx / wide + dx, gy / 4 + dy ) + 4 );
		uint32_t a[4], b[4];

		rp_colour( c, 0, a );
		rp_colour( c, 1, b );
		for( k = 0; k < 4; k++ )
		{
			first[k] += a[k] * much;
			second[k] += b[k] * much;
		}
	}
	colours = m3_word( s, rp_block( &p, x / wide, y / 4 ) + 4 );
	if( format == 28 )
	{
		uint32_t says = m3_word( s, rp_block( &p, x / 4, y / 4 ));
		uint32_t how = says >> ( 2 * ( y % 4 * 4 + x % 4 )) & 3;

		if( how == 3 )
			far = 8;
		else if( how && ( colours & 1 ))
		{
			far = 4;
			clear = how == 2;
		}
		else if( how )
			far = how == 1 ? 3 : 5;
	}
	else
	{
		int ways = 0, own = rp_far( &p, x, y, &ways );

		if( own < 0 )
		{
			uint32_t w = wide * p.n, h = 4 * p.down;
			int none, n = 0;

			own = 0;
			if( ways & 1 )
			{
				own += rp_far( &p, ( x + w - 1 ) % w, y, &none );
				own += rp_far( &p, ( x + 1 ) % w, y, &none );
				n += 2;
			}
			if( ways & 2 )
			{
				own += rp_far( &p, x, ( y + h - 1 ) % h, &none );
				own += rp_far( &p, x, ( y + 1 ) % h, &none );
				n += 2;
			}
			own = ( own + n / 2 ) / n;
		}
		far = own;
	}
	for( k = 0; k < 4; k++ )
	{
		uint32_t most = k == 3 ? 15 : 31, all = 32 * wide;
		out[k] = (( first[k] * ( 8 - far ) + second[k] * far ) * 255 + all / 2 * most ) / ( all * most );
	}
	return m3_argb( clear ? 0 : out[3], out[0], out[1], out[2] );
}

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
