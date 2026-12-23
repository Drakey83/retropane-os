/*
vid_rp.c - RetroPane OS (Dell Axim X51v): the screen for the software renderer
Copyright (C) 2026 the RetroPane OS authors

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
GNU General Public License for more details.
*/

#include "common.h"
#include "client.h"
#include "vid_common.h"
#include "platform/platform.h"
#include <retropane.h>
#include <stdio.h>

/*
The X51v's panel is 480 x 640, upright; the game plays in landscape, so it
draws 640 x 480 and the picture is turned on its way out.

This first backend is for the evaluation with the engine's own software
renderer (ref_soft): one 16-bit buffer in RAM that the renderer fills.
The port layer has no call yet to put a buffer on the screen (the C face
of the graphics service is not built), so a finished frame is counted
and goes nowhere. The real renderer (ref_rp) draws through the 2700G's
display lists and never uses this buffer.
*/

#define RP_WIDTH  640
#define RP_HEIGHT 480

static struct
{
	word *buffer;
	uint frames;
} vid_rp;

static vidmode_t rp_mode = { "640 x 480 (landscape)", RP_WIDTH, RP_HEIGHT };

qboolean R_Init_Video( ref_graphic_apis_t type )
{
	if( type != REF_SOFTWARE )
		return false; // ref_rp brings its own way to the 2700G

	if( !VID_SetMode( ))
		return false;

	host.renderinfo_changed = false;
	return true;
}

void R_Free_Video( void )
{
	if( vid_rp.buffer )
	{
		Mem_Free( vid_rp.buffer );
		vid_rp.buffer = NULL;
	}

	ref.dllFuncs.GL_ClearExtensions();
}

qboolean VID_SetMode( void )
{
	return R_ChangeDisplaySettings( RP_WIDTH, RP_HEIGHT, WINDOW_MODE_FULLSCREEN ) == rserr_ok;
}

rserr_t R_ChangeDisplaySettings( int width, int height, window_mode_t window_mode )
{
	int render_w = RP_WIDTH, render_h = RP_HEIGHT;

	// one size, the whole screen: what was asked for is not looked at
	VID_SetDisplayTransform( &render_w, &render_h );
	R_SaveVideoMode( RP_WIDTH, RP_HEIGHT, render_w, render_h, false );

	return rserr_ok;
}

int R_MaxVideoModes( void )
{
	return 1;
}

vidmode_t *R_GetVideoMode( int num )
{
	return num == 0 ? &rp_mode : NULL;
}

ref_window_type_t R_GetWindowHandle( void **handle, ref_window_type_t type )
{
	return REF_WINDOW_TYPE_NULL;
}

void VID_Info_f( void )
{
	Con_Printf( "RetroPane: %d x %d, 16 bits, %u frames\n", RP_WIDTH, RP_HEIGHT, vid_rp.frames );
}

void Platform_Minimize_f( void )
{
}

/*
The software renderer's buffer: RGB 5-6-5, as the 2700G's planes take it.
*/
qboolean SW_CreateBuffer( int width, int height, uint *stride, uint *bpp, uint *r, uint *g, uint *b )
{
	if( width != RP_WIDTH || height != RP_HEIGHT )
		return false;

	if( !vid_rp.buffer )
		vid_rp.buffer = Z_Calloc( RP_WIDTH * RP_HEIGHT * sizeof( word ));

	*stride = RP_WIDTH;
	*bpp = 2;
	*r = 31 << 11;
	*g = 63 << 5;
	*b = 31;

	return true;
}

void *SW_LockBuffer( void )
{
	return vid_rp.buffer;
}

/*
A test image's eye: with -rpshot on the command line the 30th finished
frame, and then the newest one every ten seconds, is written to the card
(the same file: the last is what the PC reads) as it is in the buffer (640 x 480 words of
RGB 5-6-5, rows from the top), in the runner's folder. The PC turns it
into a picture (`cargo xtask emu-xash`): until the port layer has a screen
call, this is how a frame is looked at.
*/
#define RP_SHOT_FRAME 30
#define RP_SHOT_FILE  "/rp-xash/frame.565"

static void RP_Shot( void )
{
	FILE *f;

	if( !Sys_CheckParm( "-rpshot" ))
		return;

	f = fopen( RP_SHOT_FILE, "wb" );
	if( !f )
	{
		Con_Printf( S_ERROR "frame %u not written: %s could not be made\n", vid_rp.frames, RP_SHOT_FILE );
		return;
	}
	fwrite( vid_rp.buffer, sizeof( word ), RP_WIDTH * RP_HEIGHT, f );
	fclose( f );
	Con_Printf( "frame %u written to %s\n", vid_rp.frames, RP_SHOT_FILE );
}

/*
A test image's stopwatch: with -rpfps on the command line, every five
seconds one line says how many frames were finished in them, as frames a
second and as the mean time of one, in whole numbers (the clock is the
port layer's exact microseconds). On the X51v this is the game's frame
rate; in the emulator it is the PC's and means nothing.
*/
static void RP_FrameRate( void )
{
	static int      asked = -1;
	static uint64_t since;
	static uint     counted;
	/* the owner, 2026-12-22: frame time first, the worst frame never
	   under 30 a second: each frame's own time, the slowest and those
	   over 33.3 ms (30 a second) and 22.2 ms (45), in the five seconds
	   and over the whole run */
	static uint64_t last_at;
	static uint     last_frame, worst_us, over30, over45, run_worst_us, run_over30, run_frames;
	uint64_t        now, span;

	if( asked < 0 )
		asked = Sys_CheckParm( "-rpfps" ) ? 1 : 0;
	if( !asked )
		return;

	now = rp_time_us();
	if( vid_rp.frames != last_frame )
	{
		if( last_at && vid_rp.frames == last_frame + 1 )
		{
			uint us = (uint)( now - last_at );

			worst_us = us > worst_us ? us : worst_us;
			over30 += us > 33333u;
			over45 += us > 22222u;
		}
		last_frame = vid_rp.frames;
		last_at = now;
	}
	if( !since )
	{
		since = now;
		counted = vid_rp.frames;
		return;
	}
	span = now - since;
	if( span < 5000000u )
		return;

	{
		uint n = vid_rp.frames - counted;
		uint tenths = (uint)(( (uint64_t)n * 10000000u ) / span );
		uint mean_us = n ? (uint)( span / n ) : 0;

		// a plain line of its own (the engine's console may be quiet), and a
		// note for the runner's screen (rp_port::progress: a | is a new
		// line there)
		fprintf( stderr, "rp-note: frame rate:|%u.%u a second|%u.%u ms a frame|(%u frames in %u ms)\n",
			tenths / 10, tenths % 10, mean_us / 1000, ( mean_us % 1000 ) / 100, n, (uint)( span / 1000 ));
		run_worst_us = worst_us > run_worst_us ? worst_us : run_worst_us;
		run_over30 += over30;
		run_frames += n;
		fprintf( stderr, "rp-frametime: the slowest frame %u.%u ms; %u of %u over 33.3 ms (under 30 a second), %u over 22.2 ms (under 45); the run so far: the slowest %u.%u ms, %u of %u over 33.3 ms\n",
			worst_us / 1000, ( worst_us % 1000 ) / 100, over30, n, over45, run_worst_us / 1000, ( run_worst_us % 1000 ) / 100, run_over30, run_frames );
		worst_us = over30 = over45 = 0;
	}
	since = now;
	counted = vid_rp.frames;
}

/*
A test run's steps, for the runner's screen (rp_port::progress: a line
`rp-step: n/5 text`, a | is a new line there). The runner says steps 1
and 2 itself (its start, the program's start); the engine's are 3 (its
first frame is finished: it is up, and a map asked for on the command
line loads next), said here, and 4 (the map plays) and 5 (it ends), said
in in_rp.c. Once each, in plain lines of their own: the engine's console
may be quiet.
*/
static void RP_Step( void )
{
	static int said;

	if( !said )
	{
		said = 1;
		/* What the screen shows next (2026-12-04: the OS's line, the 2700G
		   drawing, still said "not drawn" while the game loaded) */
		if( Cvar_VariableValue( "rp_emit" ) == 2.0f )
			fprintf( stderr, "rp-step: 3/5 Half-Life is up:|the 2700G draws|it%s. Its picture|comes next; loading|can take a minute.\n",
				XASH_LOW_MEMORY ? " (an|experiment build)" : "" );
		else
			fprintf( stderr, "rp-step: 3/5 Half-Life is up: the|software renderer%s.|Loading the map can|take minutes. The|game's picture is|not shown in this|test: its frames are|counted, not drawn.\n",
				XASH_LOW_MEMORY ? ", an|experiment build" : "" );
	}
}

/*
The last frame of a test run that ends by itself (in_rp.c), written to
the card with -rpendshot on the command line: what the engine drew, for
the PC to look at, from a run whose frames are not shown on the screen.
*/
void RP_LastShot( void )
{
	FILE *f;

	if( !Sys_CheckParm( "-rpendshot" ) || !vid_rp.buffer )
		return;

	f = fopen( RP_SHOT_FILE, "wb" );
	if( !f )
	{
		fprintf( stderr, "the last frame was not written: %s could not be made\n", RP_SHOT_FILE );
		return;
	}
	fwrite( vid_rp.buffer, sizeof( word ), RP_WIDTH * RP_HEIGHT, f );
	fclose( f );
	fprintf( stderr, "frame %u, the last, written to %s\n", vid_rp.frames, RP_SHOT_FILE );
}

void SW_UnlockBuffer( void )
{
	// the frame is whole: where the port layer's screen call will go
	vid_rp.frames++;
	RP_Step();
	RP_FrameRate();
	if( vid_rp.frames >= RP_SHOT_FRAME )
	{
		static uint64_t next;
		uint64_t        now = rp_time_us();

		if( now >= next )
		{
			next = now + 10000000u;
			RP_Shot();
		}
	}
}

/*
No OpenGL here: these are asked for by name whatever the renderer.
*/
void GL_SwapBuffers( void )
{
}

void GL_UpdateSwapInterval( void )
{
}

int GL_SetAttribute( int attr, int val )
{
	return 0;
}

int GL_GetAttribute( int attr, int *val )
{
	return 0;
}

void *GL_GetProcAddress( const char *name )
{
	return NULL;
}
