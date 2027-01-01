/*
in_rp.c - RetroPane OS (Dell Axim X51v): the buttons and the stylus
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
#include "cl_tent.h"
#include "input.h"
#include "platform/platform.h"
#include <retropane.h>
#include "rp_hl_keys.h"
#include <stdio.h>

/* Kit 118: a switch on the command line, looked up once (the test scenes'
   driver below asks every frame; Sys_CheckParm compares every word of the
   line, ~0.5% of a fight frame in run 247). The line never changes while
   the program runs, so the answer kept is the answer; keyed on the string
   literal's address (each call site passes its own). */
static int RP_Parm( const char *word )
{
	static struct
	{
		const char *word;
		int         on;
	} memo[24];
	static int n;

	for( int i = 0; i < n; i++ )
		if( memo[i].word == word )
			return memo[i].on;
	if( n == (int)( sizeof( memo ) / sizeof( memo[0] )))
		return Sys_CheckParm( word );
	memo[n].word = word;
	memo[n].on = Sys_CheckParm( word );
	return memo[n++].on;
}

/*
The OS hands over what the X51v has, already turned for landscape and the
stylus already filtered and in screen pixels (rp_input_poll). Here each
button becomes an engine key, so the game's own bindings decide what it
does (every key can be bound again in the game's menu), and the stylus
becomes the engine's mouse: a drag turns the view, as the DoomGLES does
it.

The pick (2026-11-15, the mock-up hl-controls-doomgles): the D-pad
walks and turns, its centre fires and so does a touch of the stylus,
Calendar jumps, Contacts is use, Mail crouches, Home reloads, Record
is the next weapon, the wireless button the menu. Run 46 (the user,
then): Home the menu, Record the next weapon, the wireless button
(K_AUX6) the one before, the flashlight and the second fire two touch
keys (rp_hl_keys.h). That layout is a set of default bindings over
these engine keys (not written yet: the engine reads them from its
config), not code here.
*/

static const byte rp_keys[] =
{
	[RP_KEY_UP]       = K_UPARROW,
	[RP_KEY_DOWN]     = K_DOWNARROW,
	[RP_KEY_LEFT]     = K_LEFTARROW,
	[RP_KEY_RIGHT]    = K_RIGHTARROW,
	[RP_KEY_ENTER]    = K_ENTER,
	[RP_KEY_CALENDAR] = K_AUX1,
	[RP_KEY_CONTACTS] = K_AUX2,
	[RP_KEY_MAIL]     = K_AUX3,
	[RP_KEY_HOME]     = K_AUX4,
	[RP_KEY_RECORD]   = K_AUX5,
	[RP_KEY_WIFI]     = K_AUX6, // R1_BUTTON: the second fire (run 46)
};

static struct
{
	qboolean open;
	qboolean pen_down;
	int x, y;       // where the stylus last was
	int dx, dy;     // how far it was dragged since the engine last asked
	int touch_key;  // the engine key a touch key holds down, or 0
	int keys_on;    // the touch keys shown (in a game, not a menu or the console)
	// R355's measure, for the stroke under way: move events, the engine's
	// frames, the frames with no move, the largest move in a frame, the path
	int moves, frames, still, most, path;
} in_rp;

/*
The layout's defaults, remappable (run 46). Rule 0: Xash (as Quake) execs
a default config only when no config.cfg exists, and a port that execs
its own binds at every start (ours until run 46) undoes the player's
remaps each time. Ours: the saved config carries the layout's number
(`rp_layout`, archived); `rp_defaults N` on the kit's command line execs
rp_binds.cfg only when the saved layout is older than N, so the player's
own bindings stay and a new layout from the kit still reaches the user
once.
*/
/* How opaque the touch keys are (run 47); saved, so it can be set from the
   console and stays. */
static CVAR_DEFINE_AUTO( rp_tk_alpha, "0.18", FCVAR_ARCHIVE, "RetroPane: how opaque the touch keys are, 0 to 1" );

static CVAR_DEFINE_AUTO( rp_fps_left, "0", FCVAR_ARCHIVE, "RetroPane: 1 puts the frame counter at the top left" );
static CVAR_DEFINE_AUTO( rp_layout, "0", FCVAR_ARCHIVE, "RetroPane: the button layout the saved bindings follow (rp_defaults)" );

static void RP_Defaults_f( void )
{
	int want = Cmd_Argc() > 1 ? Q_atoi( Cmd_Argv( 1 )) : 1;

	if( (int)rp_layout.value >= want )
	{
		Con_Printf( "rp_defaults: the saved bindings kept (layout %d)\n", (int)rp_layout.value );
		return;
	}
	Con_Printf( "rp_defaults: layout %d over the saved %d: rp_binds.cfg\n", want, (int)rp_layout.value );
	Cbuf_InsertText( "exec rp_binds.cfg\n" );
	Cvar_SetValue( "rp_layout", (float)want );
}

void RP_InputInit( void )
{
	Cvar_RegisterVariable( &rp_layout );
	Cvar_RegisterVariable( &rp_tk_alpha );
	Cvar_RegisterVariable( &rp_fps_left );
	Cvar_Get( "rp_touchkeys", "0", 0, "RetroPane: 1 while the touch keys are shown (in_rp.c sets it)" );
	/* R351's measure (-rptaplog): the stylus's place and the menu's own
	   view of each press, in the run's log (BaseMenu.cpp reads the cvar) */
	Cvar_Get( "rp_taplog", RP_Parm( "-rptaplog" ) ? "1" : "0", 0, "RetroPane: 1 logs each stylus press and what the menu makes of it" );
	Cmd_AddCommand( "rp_defaults", RP_Defaults_f, "RetroPane: rp_binds.cfg when the saved layout is older than the argument" );
}

/*
The touch keys drawn (the engine's Platform_DrawCursor, after its HUD and
console), as the mock-up hl-controls-doomgles shows them: silver glass
pills labelled LIGHT and FIRE 2, the label dark on the glass; held, the
blue glow (the OS's selection, Aero not Metro). Drawn with the engine's own
fill and text, so ref_rp's 2D layer draws them like the HUD: a few fills of
graded alpha make the glass's light from top to bottom, one pixel cut from
each corner rounds it.
*/
static void RP_GlassKey( int x, int y, int w, int h, const char *label, qboolean held )
{
	float       k = bound( 0.0f, rp_tk_alpha.value, 1.0f );
	byte        rim = (byte)( 210 * k ), body = (byte)( 200 * k ), shine = (byte)( 60 * k );

	static const byte top[3] = { 238, 242, 246 }, bottom[3] = { 168, 178, 190 };
	static const byte glow_top[3] = { 150, 200, 245 }, glow_bottom[3] = { 40, 110, 200 };
	const byte *a = held ? glow_top : top, *b = held ? glow_bottom : bottom;
	const int   bands = 8;
	rgba_t      ink = { 34, 40, 48, (byte)( 255 * ( 0.4f + 0.6f * k )) }; /* the label stays readable */
	int         tw = 0, th = 0;

	/* the rim: the rectangle less its four corner pixels */
	ref.dllFuncs.FillRGBA( kRenderTransTexture, x + 1, y, w - 2, h, 70, 82, 96, rim );
	ref.dllFuncs.FillRGBA( kRenderTransTexture, x, y + 1, 1, h - 2, 70, 82, 96, rim );
	ref.dllFuncs.FillRGBA( kRenderTransTexture, x + w - 1, y + 1, 1, h - 2, 70, 82, 96, rim );
	/* the body, lit from the top */
	for( int i = 0; i < bands; i++ )
	{
		int y0 = y + 1 + ( h - 2 ) * i / bands, y1 = y + 1 + ( h - 2 ) * ( i + 1 ) / bands;

		ref.dllFuncs.FillRGBA( kRenderTransTexture, x + 1, y0, w - 2, y1 - y0,
			a[0] + ( b[0] - a[0] ) * i / ( bands - 1 ), a[1] + ( b[1] - a[1] ) * i / ( bands - 1 ),
			a[2] + ( b[2] - a[2] ) * i / ( bands - 1 ), body );
	}
	/* the glass's shine on its upper half */
	ref.dllFuncs.FillRGBA( kRenderTransTexture, x + 2, y + 2, w - 4, ( h - 4 ) / 2, 255, 255, 255, shine );
	if( held )
		ink[0] = ink[1] = ink[2] = 255;
	Con_DrawStringLen( label, &tw, &th );
	Con_DrawString( x + ( w - tw ) / 2, y + ( h - th ) / 2, label, ink );
}

void Platform_DrawCursor( void )
{
	if( !in_rp.keys_on )
		return;
	RP_GlassKey( RP_TK_X( 0 ), RP_TK_Y( 0 ), RP_TK_W, RP_TK_H, "LIGHT", in_rp.touch_key == K_C_BUTTON );
	RP_GlassKey( RP_TK_X( 1 ), RP_TK_Y( 1 ), RP_TK_W, RP_TK_H, "FIRE 2", in_rp.touch_key == K_Z_BUTTON );
}

/*
The frame counter (cl_showfps), as every other game shows it (R1443): the
small tag of black glass at the top right (rp_fps_left: the left), its picture made by the old
games' own counter (personality/ce/host/src/sys/fps.rs writes fps_tag.h, and
its test fails when the two are no longer one), so they can't drift apart.
Three pictures a frame where Xash's line of text was one a letter.
*/
#include "fps_tag.h"

void RP_DrawFPS( int fps )
{
	static int tag;
	const int  x = rp_fps_left.value ? RP_FPS_IN : refState.width - RP_FPS_IN - RP_FPS_W;

	if( !tag )
		tag = ref.dllFuncs.GL_LoadTexture( "#rp_fps.tga", rp_fps_tag, sizeof( rp_fps_tag ), TF_NOMIPMAP|TF_ALLOW_NEAREST );
	if( !tag )
		return;
	fps = bound( 0, fps, 99 );
	ref.dllFuncs.GL_SetRenderMode( kRenderTransTexture );
	ref.dllFuncs.Color4ub( 255, 255, 255, 255 );
#define RP_FPS_PIECE( to, from, w ) ref.dllFuncs.R_DrawStretchPic( x + ( to ), RP_FPS_IN, ( w ), RP_FPS_H, \
	(float)( from ) / RP_FPS_SHEET_W, 0.0f, (float)(( from ) + ( w )) / RP_FPS_SHEET_W, (float)RP_FPS_H / RP_FPS_SHEET_H, tag )
	RP_FPS_PIECE( 0, 0, RP_FPS_W );
	if( fps >= 10 )
		RP_FPS_PIECE( RP_FPS_DIGITS, RP_FPS_W + fps / 10 * RP_FPS_DIGIT, RP_FPS_DIGIT );
	RP_FPS_PIECE( RP_FPS_DIGITS + RP_FPS_DIGIT, RP_FPS_W + fps % 10 * RP_FPS_DIGIT, RP_FPS_DIGIT );
#undef RP_FPS_PIECE
	ref.dllFuncs.GL_SetRenderMode( kRenderNormal );
}

/* The touch key at the game's (x, y), or -1. */
static int RP_TouchKeyAt( int x, int y )
{
	for( int k = 0; k < RP_TK_COUNT; k++ )
		if( x >= RP_TK_X( k ) && x < RP_TK_X( k ) + RP_TK_W && y >= RP_TK_Y( k ) && y < RP_TK_Y( k ) + RP_TK_H )
			return k;
	return -1;
}

/*
A test image's memory log: with -rpmemlist on the command line the
engine's own list of its memory pools (its `memlist` command, with every
block of 64 KiB or more and the source line that asked for it) is printed
every five seconds. Where a game's memory goes is read from the run's log.
*/
static void RP_MemoryLog( void )
{
	static int      asked = -1;
	static uint64_t next;
	uint64_t        now;

	if( asked < 0 )
		asked = RP_Parm( "-rpmemlist" ) ? 1 : 0;
	if( !asked )
		return;

	now = rp_time_us();
	if( now < next )
		return;
	next = now + 5000000u;
	Cbuf_AddText( "memlist 256\nrp_memsum\n" ); /* R335: the pools by line too */
}

/*
A number of seconds after a word of the command line; 0 without it.
*/
static uint RP_Seconds( const char *parm )
{
	char value[16];
	int  n;

	if( !Sys_GetParmFromCmdLine( parm, value ))
		return 0;
	n = Q_atoi( value );
	return n > 0 ? (uint)n : 0;
}

/*
A test run that ends by itself, and its last two steps for the runner's
screen (rp_port::progress; steps 1 to 3 are the runner's and vid_rp.c's).

The engine never stops once a map plays, and a run on the X51v has to
come back to the loader with its log. Two words of the command line:

-rpend <seconds>    the run ends that long after the map began to play
                    (the client is active): the time that is measured
-rplimit <seconds>  the run ends when the port layer's clock (which
                    starts with the runner, as the clock on its screen)
                    passes this, whatever the engine is doing: a map
                    that never loads, a run left in the menu

Ending is the engine's own `quit`, queued as if typed: it disconnects,
shuts its parts down in its own order and returns from its main, so the
runner brings the sound down and hands the log back. A hang (no frame
at all) is not this code's to end: the loader's run limit does that.
With -rpendshot the last frame is written to the card first (vid_rp.c),
once, where it cannot disturb a frame being timed.
*/
void RP_LastShot( void );
#ifdef RP_NO_BOT // the game as shipped: the test player is left out (xash.rs `shipped`)
static void RP_Bot( void ) { }
#else
void RP_Bot( void ); // bot_rp.c (R737)
#endif
int RP_TapePlaying( void ); // tape_rp.c (K13): a taped replay, its words its own
/* ref_rp (the renderer's module, ref/soft r_emit.c), through two of its
   settings: `rp_gpu` is 1 while the 2700G draws the frames; the end shot
   is then one frame drawn both ways, the 2700G's picture and the software
   renderer's of the same view, both written by the renderer (`rp_both`:
   1 asked, 2 written). */

/*
-rpwalk: Gordon walks the map on the while a run plays (2026-11-16: a varied test through the
corridors, the view sweeping the map's brushes and its people). Forward all the time, steered: five
times a second three probe lines (ahead, 40 degrees left and right, 128 units, at waist height)
through the engine's own client trace, and a turn toward the more open side when ahead is blocked;
standing still for a second (a wall, a corner, a person) a turn of about 180 degrees, a jump and the
use key; the use key also when something is close ahead, so doors open. God mode so nothing ends the
walk; the cheats are the single-player engine's own (sv_cheats). The first walk, on a timer, ran
into walls.
*/
static float RP_Probe( float yaw_deg )
{
	vec3_t     start, end;
	pmtrace_t  tr;
	float      a = DEG2RAD( yaw_deg );

	VectorCopy( cl.simorg, start );
	start[2] += 8.0f;
	end[0] = start[0] + 128.0f * cosf( a );
	end[1] = start[1] + 128.0f * sinf( a );
	end[2] = start[2];
	tr = CL_TraceLine( start, end, PM_NORMAL );
	return tr.fraction;
}

/*
The people to walk among: the nearest monster the client sees this frame
(a stepping studio model, not a player), 80 to 2000 units away and not
one of the last four reached; its index, or 0.
*/
static int rp_reached[4], rp_reached_at;

static int RP_Person( vec3_t to )
{
	int   best = 0;
	float best_d = 2000.0f * 2000.0f;

	for( int i = cl.maxclients + 1; i < clgame.maxEntities; i++ )
	{
		cl_entity_t *e = CL_GetEntityByIndex( i );
		vec3_t       d;
		float        dd;
		int          seen = 0;

		if( !e || !e->model || e->model->type != mod_studio || e->curstate.messagenum != cl.parsecount
			|| e->curstate.movetype != MOVETYPE_STEP )
			continue;
		for( int k = 0; k < 4; k++ )
			seen |= rp_reached[k] == i;
		if( seen )
			continue;
		VectorSubtract( e->origin, cl.simorg, d );
		d[2] = 0.0f;
		dd = DotProduct( d, d );
		if( dd < best_d && dd > 80.0f * 80.0f )
		{
			best_d = dd;
			best = i;
			VectorCopy( d, to );
		}
	}
	return best;
}

/*
-rptour <map>,<map>: the walk goes on to these maps in turn (kit 51, R309:
the sky, water and conveyors are few in c1a0; c2a5 opens on 44 sky and 4
water faces, c2a4b on 35 conveyor faces, counted from each map's start in
its own visibility data). The run's play is shared out evenly: the first
map its share (the same walk as run 50 for the frame rate), then each
listed one, started by `map` (a new game there: god mode and the walk's
settings given again once it plays).
*/
static int RP_Tour( uint64_t ms, int *started )
{
	static char     list[64];
	static int      have = -1, at; // the maps gone to
	static uint64_t share;
	char            name[32];
	const char      *p;
	int             k = 0;

	if( have < 0 )
	{
		have = Sys_GetParmFromCmdLine( "-rptour", list ) ? 1 : 0;
		if( have )
		{
			int n = 1;

			for( p = list; *p; p++ )
				n += *p == ',';
			share = (uint64_t)RP_Seconds( "-rpend" ) * 1000u / (uint64_t)( n + 1 );
		}
	}
	if( !have || !share || ms < share * (uint64_t)( at + 1 ))
		return 0;
	// the next map's name
	p = list;
	for( int i = 0; i < at && p; i++ )
	{
		p = Q_strchr( p, ',' );
		if( p )
			p++;
	}
	if( !p || !*p )
		return 0;
	while( p[k] && p[k] != ',' && k < (int)sizeof( name ) - 1 )
	{
		name[k] = p[k];
		k++;
	}
	name[k] = 0;
	at++;
	fprintf( stderr, "rp-walk: on to %s (%u s into the play)\n", name, (uint)( ms / 1000 ));
	Cbuf_AddText( va( "-forward\n-left\n-right\nmap %s\n", name ));
	*started = 0;
	return 1;
}

/*
The walk at a fixed step (2026-11-17: fixed-step walk; run 54: two runs of
one kit differed by up to 10%, the walk's views following its own timing).
The game's time goes on 1/30 s a frame whatever the frame took
(`host_framerate`, the engine's own lock), the walk's timers read the
game's clock, and the random generator starts from one seed, so every run
plays the same frames in the same order: server, physics, sound, HUD and
all, the whole game (a `timedemo` replays the client only). The score is
the real time those frames took, logged every RP_WALK_WINDOW frames from
the walk's start: two kits compare window by window.
*/
#define RP_WALK_STEP   "0.0333333"
#define RP_WALK_WINDOW 250

static void RP_ScoreAs( const char *what );

static void RP_WalkScore( void )
{
	RP_ScoreAs( "rp-walk" );
}

/* R335 (2026-11-19): each frame's own time beside the window's: the slowest
   frame and the frames over 50 and 100 ms (ref_rp's R335 line says which
   of its own slow frames rebuilt a texture: that counter is in another
   module). */
/* The walk's score under another yardstick's name (kit 78: the cascade). */
static void RP_ScoreAs( const char *what )
{
	static uint32_t frames, worst_us, worst_at, over50, over100;
	static uint64_t t0, from, last;
	uint64_t        now = rp_time_us();

	if( !frames )
		t0 = from = last = now;
	else
	{
		uint32_t dt = (uint32_t)( now - last );

		if( dt > worst_us )
		{
			worst_us = dt;
			worst_at = frames + 1;
		}
		/* each hitch on its own line, in the log's order with the
		   runner's card lines (-rpplayopens): what fell inside it */
		/* (a run of them is said for its first 24 only: in the emulator
		   every frame is one, and they filled its run log before a
		   test's own lines; a fast frame starts the count again) */
		{
			static uint32_t row;
			static int      rp_play_quiet = -1;

			if( rp_play_quiet < 0 )
				rp_play_quiet = RP_Parm( "-rpplay" ) ? 1 : 0;

			row = dt > 50000u ? row + 1 : 0;
			if( row == 25 )
				fprintf( stderr, "%s: frame %u: 24 slow frames in a row, the rest of the row not listed (the windows' counts have them)\n", what, frames + 1 );
			/* run 318 (the play): a line for every frame over 50 ms filled the
			   card's log by 9 minutes and its writing was ~4% of the slow
			   frames' samples; in played runs (-rpplay) only frames over 100
			   ms are listed (the windows' counts have the rest) */
			if( dt > ( rp_play_quiet ? 100000u : 50000u ) && row <= 24 )
				fprintf( stderr, "%s: frame %u took %u ms (%u to %u ms on rp_time_us)\n", what, frames + 1, dt / 1000u,
					(uint32_t)( last / 1000u ), (uint32_t)( now / 1000u ));
		}
		over50 += dt > 50000u;
		over100 += dt > 100000u;
	}
	last = now;
	frames++;
	if( frames % RP_WALK_WINDOW == 0 )
	{
		fprintf( stderr, "%s: frames %u-%u one by one: the slowest %u.%u ms (frame %u), %u over 50 ms, %u over 100 ms; the window ends at %u ms on rp_time_us (the samples' step mark)\n",
			what, frames - RP_WALK_WINDOW + 1, frames, worst_us / 1000u, worst_us / 100u % 10u, worst_at, over50, over100,
			(uint32_t)( now / 1000u ));
		worst_us = worst_at = over50 = over100 = 0;
	}
	if( frames % RP_WALK_WINDOW == 0 )
	{
		uint32_t ms = (uint32_t)(( now - from ) / 1000u ), all = (uint32_t)(( now - t0 ) / 1000u );

		/* where the player is: the same in every run when the frames are */
		fprintf( stderr, "%s: frames %u-%u took %u ms (%u.%u fps); frames 1-%u %u ms (%u.%u fps); at %d %d %d\n",
			what, frames - RP_WALK_WINDOW + 1, frames, ms, RP_WALK_WINDOW * 10000u / ( ms ? ms : 1 ) / 10u,
			RP_WALK_WINDOW * 10000u / ( ms ? ms : 1 ) % 10u, frames, all,
			(uint32_t)( (uint64_t)frames * 10000u / ( all ? all : 1 ) / 10u ),
			(uint32_t)( (uint64_t)frames * 10000u / ( all ? all : 1 ) % 10u ),
			(int)cl.simorg[0], (int)cl.simorg[1], (int)cl.simorg[2] );
		from = now;
	}
}

static void RP_Walk( uint64_t played_us )
{
	static int      started, turn; // turn: 0 none, 1 left, -1 right
	static uint64_t next, stuck_check, turn_until, used, active_at, fx_next;
	static int      toured, count; // a map of the tour started: wait for it (its server count)
	static vec3_t   last;
	static double   game0 = -1.0;
	uint64_t        ms;
	int             want = turn;

	/* the game's clock, not the wall's: the same frames every run */
	(void)played_us;
	if( game0 < 0.0 && CL_Active( ))
		game0 = cl.time;
	ms = game0 < 0.0 ? 0 : (uint64_t)(( cl.time - game0 ) * 1000.0 );

	if( RP_Tour( ms, &started ))
	{
		turn = 0;
		active_at = 0;
		toured = 1;
		count = cl.servercount;
		return;
	}
	// a tour's map coming up: the walk waits until it has played 3 s (the
	// first map's walk starts at once, as run 50's)
	if( toured && ( !CL_Active( ) || cl.servercount == count ))
	{
		active_at = 0;
		return;
	}
	if( !active_at )
		active_at = ms;
	if( toured && !started && ms - active_at < 3000 )
		return;
	if( !started )
	{
		started = 1;
		/* the suit first (2026-11-17: tests measure with the HUD, and the
		   touch keys show only with the suit; without it the game ignored
		   impulse 100, so the runs to 53 had no flashlight), the
		   flashlight once it is picked up */
		Cbuf_AddText( "sv_cheats 1\ngod\ngive item_suit\nwait\nwait\nwait\nimpulse 100\nvolume 0.05\nMP3Volume 0\n+forward\n" ); // quiet: nobody is listening (2026-11-16) // the flashlight on (R308: its dynamic light every frame)
		/* kit 74's check (-rpfx): the MP5 held firing, so every frame has
		   the effects R320 draws (muzzle flashes, tracers, impact sparks:
		   sprites, beams, particles); not for the timed walk */
		if( RP_Parm( "-rpfx" ))
			Cbuf_AddText( "give weapon_egon\ngive ammo_gaussclip\ngive ammo_gaussclip\nwait\nweapon_egon\nwait\nwait\n+attack\n" );
		VectorCopy( cl.simorg, last );
		stuck_check = ms + 1000;
		turn_until = next = used = 0;
	}
	/* -rpfx: the gluon gun's ammunition topped up every 4 s, so it never
	   stops firing (its beam and sprites in every frame, the end shot too) */
	/* R340 (the lead, run 297: the stalls, the hitches and the flashing come
	   most with the flashlight on): the walk keeps it lit. The game's
	   battery lasts 120 s (1.2 s a unit) and fills in 20 s, and the
	   light goes out by itself at empty, so one more impulse 100 every
	   145 s of the game's clock lights it again: on for 120 s of every
	   145, the same frames every run. */
	{
		static uint64_t flash_next = 145000;

		if( ms >= flash_next )
		{
			flash_next += 145000;
			Cbuf_AddText( "impulse 100\n" );
		}
	}
	if( ms >= fx_next && RP_Parm( "-rpfx" ))
	{
		fx_next = ms + 4000;
		Cbuf_AddText( "give ammo_gaussclip\n" );
	}
	if( ms >= stuck_check )
	{
		vec3_t d;

		VectorSubtract( cl.simorg, last, d );
		VectorCopy( cl.simorg, last );
		stuck_check = ms + 1000;
		if( DotProduct( d, d ) < 16.0f * 16.0f )
		{
			// a wall or a corner: about face, and a jump for a step
			want = 1;
			turn_until = ms + 850;
			Cbuf_AddText( "+jump\nwait\n-jump\n+use\nwait\n-use\n" );
		}
	}
	if( ms >= turn_until && ms >= next )
	{
		float yaw = cl.viewangles[YAW];
		float ahead = RP_Probe( yaw );

		next = ms + 200;
		// something close ahead: a door opens to the use key (once a second)
		if( ahead < 0.5f && ms >= used )
		{
			used = ms + 1000;
			Cbuf_AddText( "+use\nwait\n-use\n" );
		}
		vec3_t to;
		int    who = RP_Person( to );

		if( ahead > 0.5f && who )
		{
			// toward the person, while the way ahead is open
			float diff = RAD2DEG( atan2f( to[1], to[0] )) - yaw;

			while( diff > 180.0f )
				diff -= 360.0f;
			while( diff < -180.0f )
				diff += 360.0f;
			want = diff > 15.0f ? 1 : diff < -15.0f ? -1 : 0;
			if( DotProduct( to, to ) < 120.0f * 120.0f )
			{
				// reached: the next person next time
				rp_reached[rp_reached_at++ & 3] = who;
			}
		}
		else if( ahead > 0.9f )
			want = 0;
		else
			want = RP_Probe( yaw + 40.0f ) >= RP_Probe( yaw - 40.0f ) ? 1 : -1;
	}
	if( want != turn )
	{
		if( turn == 1 )
			Cbuf_AddText( "-left\n" );
		else if( turn == -1 )
			Cbuf_AddText( "-right\n" );
		if( want == 1 )
			Cbuf_AddText( "+left\n" );
		else if( want == -1 )
			Cbuf_AddText( "+right\n" );
		turn = want;
	}
}

/* R682 (the pick): the picture the ring's Games card shows is the frame the
   play is left at, and the engine's quit comes with its menu over it. So
   the player's quit first puts the menu away and draws two frames of play,
   says so (`rp-left:`: the runner makes the picture as the chip is given
   back), and only then quits, by the engine's own other word for it. Rule
   0: a console keeps the picture its quit menu is drawn over, or asks
   every game to save one. A scripted run and a quit outside play quit at
   once, their picture left alone. */
static int rp_leaving;

static qboolean RP_Scripted( void )
{
	return RP_Parm( "-rpwalk" ) || RP_Parm( "-rpcascade" ) || RP_Parm( "-rpfight" ) || RP_Parm( "-rpbot" )
		|| RP_Parm( "-rpdemoshots" ) || RP_Seconds( "-rpend" ) || RP_Seconds( "-rplimit" ) || RP_TapePlaying( );
}

static void RP_Quit_f( void )
{
	if( rp_leaving )
		return;
	if( !CL_Active( ) || cls.demoplayback || RP_Scripted( ))
	{
		Cbuf_AddText( "exit\n" );
		return;
	}
	rp_leaving = 1;
	UI_SetActiveMenu( false );
}

static void RP_Leave( void )
{
	static int taken;

	if( !taken )
	{
		/* (the engine's own "quit" is there by the first frame; "exit" is
		   the same command and stays its) */
		taken = 1;
		Cmd_RemoveCommand( "quit" );
		Cmd_AddRestrictedCommand( "quit", RP_Quit_f, "leave the game, its last frame kept as its picture" );
	}
	if( rp_leaving > 0 && ++rp_leaving > 3 )
	{
		rp_leaving = -1;
		if( CL_Active( ))
			fprintf( stderr, "rp-left: the play is left at this frame\n" );
		Cbuf_AddText( "exit\n" );
	}
}

static void RP_End( void )
{
	static int      state = -1; // 0: before the map plays, 1: it plays, 2: ending, 3: waiting for the frame drawn both ways
	static uint64_t asked;
	static uint     end, limit;
	static uint64_t played_from;
	uint64_t        now;
	const char      *why = NULL;
	int             tape_may;

	RP_Leave( );
	/* K13: the taped run (tape_rp.c) every frame, first: its clock, its
	   segments' saves and loads, its commands; whether the bot may play */
	{
		int RP_TapeEvents( void );

		tape_may = RP_TapeEvents( );
	}
	if( state < 0 )
	{
		end = RP_Seconds( "-rpend" );
		limit = RP_Seconds( "-rplimit" );
		state = 0;
		/* the fixed step and the seed from the first frame, before the
		   map loads: its scientists and doors move from its first
		   frame, in game time */
		if( RP_Parm( "-rpwalk" ) || RP_Parm( "-rpcascade" ) || RP_Parm( "-rpfight" ) || RP_Parm( "-rpbot" ))
		{
			COM_SetRandomSeed( 0x5EED );
			Cvar_Set( "host_framerate", RP_WALK_STEP );
		}
	}
	if( state == 2 )
		return;

	now = rp_time_us();
	if( state == 3 )
	{
		// the frame drawn both ways is written (or none came in 5 s)
		if( Cvar_VariableValue( "rp_both" ) != 2.0f && now - asked < 5000000u )
			return;
		state = 2;
		Cbuf_AddText( "quit\n" );
		return;
	}
	if( state == 4 )
	{
		// R425: the scene table written by ref_rp's next frame (or 2 s)
		if( Cvar_VariableValue( "rp_partsave" ) != 2.0f && now - asked < 2000000u )
			return;
		state = 2;
		RP_LastShot();
		Cbuf_AddText( "quit\n" );
		return;
	}
	/* run 316 (runs 314 and 316: the first opening of the menu a frame of 1.8
	   s, the heap 3 MiB larger after it): the menu makes its fonts and
	   loads its pictures the first time it is drawn. Rule 0: upstream pays
	   that when the player first asks for the menu, in the middle of play;
	   ours pays it once as the map starts, where the loading has the
	   player waiting anyway: the menu opened for two frames and closed
	   again (-rpnomenuwarm: not). */
	{
		static int warm;

		/* (-rpmenuhold: left open, a test's look at the menu in a game) */
		if( warm > 0 && ++warm > 3 && !RP_Parm( "-rpmenuhold" ))
		{
			warm = -1;
			UI_SetActiveMenu( false );
		}
		if( state == 0 && CL_Active( ) && !warm && !RP_Parm( "-rpmenu" ) && !RP_Parm( "-rpnomenuwarm" )
			&& !RP_Parm( "-rpwalk" ) && !RP_Parm( "-rpcascade" ) && !RP_Parm( "-rpfight" )
			&& !RP_Parm( "-rpbot" ) && !RP_Parm( "-rpdemoshots" ) && !RP_TapePlaying( )) /* the scripted runs keep their frames (a demo's render
			   too: the first, 2026-12-07, held the warmed menu over every frame) */
		{
			warm = 1;
			UI_SetActiveMenu( true );
		}
	}
	if( state == 0 && CL_Active( ))
	{
		state = 1;
		played_from = now;
		/* -rprecord (R340 after run 368a): the play kept as the engine's own
		   demo (rpplay.dem, held in RAM by the port's files until the run
		   quits: no card write while the user plays), so the PC can play
		   the very route back on the X51v, hands-free, with each switch:
		   the glitches came only in the plays, never in a scripted one */
		if( RP_Parm( "-rprecord" ))
			Cbuf_AddText( "record rpplay\n" );
		if( end )
			fprintf( stderr, "rp-step: 4/5 The map plays.|Its frame rate is|below, new every|5 seconds. The run|ends by itself|after %u s of play.\n", end );
		else if( limit )
			fprintf( stderr, "rp-step: 4/5 The map plays.|Its frame rate is|below, new every|5 seconds. The run|ends by itself with|the clock at %u:%02u.\n", limit / 60, limit % 60 );
		else
			fprintf( stderr, "rp-step: 4/5 The map plays.|Its frame rate is|below, new every|5 seconds. It does|not end by itself:|soft reset to stop.\n" );
	}

	/* -rpbothevery S (R352 after run 373a): every S seconds of play a
	   frame drawn both ways, the 2700G's and the software renderer's
	   pictures kept as a numbered pair (r_emit.c), for the PC to find the
	   faces the chip was given wrong; at most 40 pairs */
	if( state == 1 )
	{
		static uint     every, n;
		static uint64_t next;
		static int      read;

		if( !read )
		{
			read = 1;
			every = RP_Seconds( "-rpbothevery" );
			next = now + (uint64_t)every * 1000000u;
		}
		if( every && n < 40 && now >= next && Cvar_VariableValue( "rp_both" ) != 1.0f )
		{
			n++;
			Cvar_SetValue( "rp_bothn", (float)n );
			Cvar_SetValue( "rp_both", 1.0f );
			next = now + (uint64_t)every * 1000000u;
		}
	}
	/* -rpburst S (R352 after run 374a: the flicker is a face bright one frame
	   and back the next, which no single picture shows): every S seconds
	   of play the next 8 frames' 2700G pictures kept (shot-<frame>.565,
	   ref_rp's rp_shot), at most 12 bursts, for the PC to find what
	   changes between neighbours while the view barely moves */
	if( state == 1 )
	{
		static uint     every, bursts, left;
		static uint64_t next;
		static int      read;

		if( !read )
		{
			read = 1;
			every = RP_Seconds( "-rpburst" );
			next = now + (uint64_t)every * 1000000u;
		}
		if( every && !left && bursts < 12 && now >= next )
		{
			bursts++;
			left = 8;
			next = now + (uint64_t)every * 1000000u;
		}
		/* (ref_rp clears it after each picture: asked again a frame) */
		if( left )
		{
			left--;
			Cvar_SetValue( "rp_shot", 1.0f );
		}
	}

	/* -rpburstat a,b,... (R423 after run 375a: the glitch times, lined up
	   with the run's seconds record, fall on seconds the chip drew 0-6
	   frames; the 45 s bursts never landed there): a burst of 8 frames'
	   2700G pictures at each listed second of play (at most 16), so the
	   pictures are taken where the user saw the glitches */
	if( state == 1 )
	{
		static uint at[16];
		static int  n = -1, next, left;

		if( n < 0 )
		{
			char        list[96];
			const char *p = list;

			n = 0;
			if( Sys_GetParmFromCmdLine( "-rpburstat", list ))
			{
				while( *p && n < 16 )
				{
					int s = Q_atoi( p );

					if( s > 0 )
						at[n++] = (uint)s;
					p = Q_strchr( p, ',' );
					if( !p )
						break;
					p++;
				}
				fprintf( stderr, "rp-burst: %d bursts of 8 pictures at the listed seconds of play (-rpburstat)\n", n );
			}
		}
		if( !left && next < n && now - played_from >= (uint64_t)at[next] * 1000000u )
		{
			fprintf( stderr, "rp-burst: burst %d at %u s of play\n", next + 1, (uint)(( now - played_from ) / 1000000u ));
			next++;
			left = 8;
		}
		if( left )
		{
			left--;
			Cvar_SetValue( "rp_shot", 1.0f );
		}
	}

	/* -rpmenu (R340, run 300: the game fell back to its menu, and there
	   the 2700G's event bit 9 came about once a frame, 1,932 in under a
	   minute, with a stall among them; no texture written, no model, no
	   flashlight): the game left for its menu 3 s into the map, on
	   purpose, the run ending by its clock as any: the stall's test bed
	   with nobody playing. */
	if( state == 1 && RP_Parm( "-rpmenu" ))
	{
		static int left;

		if( !left && now - played_from > 3000000u )
		{
			left = 1;
			fprintf( stderr, "rp-menu: the game left for its menu (-rpmenu)\n" );
			Cbuf_AddText( "disconnect\n" );
		}
		/* -rpmenutext (run 302: the bare menu, 392 strips a frame, gave 4
		   events in 3 minutes; run 300's, with the error's console text
		   over it, 876 strips a frame, gave 70 a second): the console
		   opened over the menu 2 s later, its text the many small
		   see-through quads */
		/* -rptaplog (R351's measure): the Audio menu opened 2 s later, its
		   sliders there for the emulator's taps */
		if( left >= 1 && RP_Parm( "-rptaplog" ))
		{
			/* each options menu in turn, 2 s apart (the menu lists its
			   controls and their sizes as it comes up), the Audio menu
			   last and kept: its sliders there for the emulator's taps */
			static const char *menus[] = { "menu_options", "menu_controls", "menu_advcontrols", "menu_gameoptions", "menu_video",
				"menu_vidoptions", "menu_vidmodes", "menu_newgame", "menu_saveload", "menu_loadgame", "menu_audio" };
			static uint64_t next;

			if( !next )
				next = played_from + 5000000u;
			if( left - 1 < (int)ARRAYSIZE( menus ) && now >= next )
			{
				next = now + 2000000u;
				fprintf( stderr, "rp-menu: %s opened (-rptaplog)\n", menus[left - 1] );
				Cbuf_AddText( va( "%s\n", menus[left - 1] ));
				left++;
			}
		}
		if( left == 1 && now - played_from > 5000000u && RP_Parm( "-rpmenutext" ))
		{
			left = 2;
			fprintf( stderr, "rp-menu: the console opened over the menu (-rpmenutext)\n" );
			Cbuf_AddText( "toggleconsole\n" );
		}
	}
	if( state == 1 && RP_Parm( "-rpwalk" ))
	{
		RP_Walk( now - played_from );
		RP_WalkScore();
	}
	/* R737: the campaign bot (bot_rp.c), every frame a map plays; it
	   follows the maps' own level changes, so the run's state stays 1 */
	/* (the bot only inside a taped run's segment, tape_may above) */
	if( RP_Parm( "-rpbot" ) && state >= 1 && tape_may )
		RP_Bot( );
	/*
	R431's check (a test run's word): -rpautosave asks the game for its
	autosave at 12 s of play and again at 24 s (the second finds the
	first's files: the old save renamed, the state files replaced), so a
	scripted run has the save's card writes in it. Run 431b's autosave
	froze a frame for 1.15 s.
	*/
	if( state == 1 && RP_Parm( "-rpautosave" ))
	{
		static int saves;
		unsigned   ms = ( now - played_from ) / 1000u;

		if( saves < 2 && ms > 12000u * (unsigned)( saves + 1 ))
		{
			saves++;
			fprintf( stderr, "rp-save: autosave %d asked at %u ms of play (-rpautosave)%c", saves, ms, 10 );
			Cbuf_AddText( "autosave\n" );
		}
	}
	/*
	The cascade's yardstick (R324, 2026-11-17; kit 76's play: 12 fps, 4.6
	at its worst). -rpcascade on c1a0e: the fixed step and seed of the
	walk, the suit and god mode at 2 s of game time, then at 4 s the
	map's own cascade fired (`fire probe_arm_mm`, the SDK's cheat: the
	probe arm's multi_manager, which runs the explosions, beams, shakes
	and debris as the map scripts them), the player standing where the
	map starts the user. Every run plays the same frames; scored from the
	firing, window by window as the walk ("rp-cascade: frames...").
	*/
	if( state == 1 && RP_Parm( "-rpcascade" ))
	{
		static double game0 = -1.0;
		static int    stage;
		double        ms;

		if( game0 < 0.0 && CL_Active( ))
			game0 = cl.time;
		ms = game0 < 0.0 ? 0.0 : ( cl.time - game0 ) * 1000.0;
		if( stage == 0 && ms > 2000.0 )
		{
			stage = 1;
			/* the player held in the chamber facing the zapper (noclip: no
			   floor needed), so the cascade is in view */
			Cbuf_AddText( "sv_cheats 1\ngod\ngive item_suit\nnoclip\nrp_setpos 1400 624 -260 -40 0\n" ); // the zapper at 1664 624 0: ahead, 40 degrees up
		}
		else if( stage == 1 && ms > 4000.0 )
		{
			stage = 2;
			fprintf( stderr, "rp-cascade: fired (fire probe_arm_mm) at %u ms of game time\n", (unsigned)ms );
			Cbuf_AddText( "fire probe_arm_mm\n" );
			/* -rpcalm: the sampled play is the calm frames 1-250 alone */
			if( RP_Parm( "-rpcalm" ))
				fprintf( stderr, "rp-step: 4/5 The cascade's|calm frames: 1|to 250.\n" );
		}
		else if( stage == 2 )
		{
			static uint32_t frames;

			RP_ScoreAs( "rp-cascade" );
			/*
			-rpstorm (2026-11-18): on top of the cascade's own debris,
			every frame a burst of 40 metal gib pieces (4 s of life) is
			thrown around the zapper, in view, by the engine's own
			R_BreakModel (the call TE_BREAKMODEL makes), so the temporary
			entities stay at the engine's limit (max_tents, 500) for the
			whole scored run: the worst a scene can throw at the debris
			path. The model is the first gib model the map has loaded
			(named once in the log).
			*/
			if( RP_Parm( "-rpstorm" ))
			{
				static int gib = -1;

				if( gib < 0 )
				{
					gib = 0;
					for( int m = 1; m < MAX_MODELS && !gib; m++ )
						if( cl.models[m] && cl.models[m]->type == mod_studio && Q_stristr( cl.models[m]->name, "gibs" ))
							gib = m;
					fprintf( stderr, "rp-storm: 40 pieces a frame of model %d (%s), 4 s each: the temporary entities held at the limit (%d)\n",
						gib, gib ? cl.models[gib]->name : "none loaded", GI->max_tents );
				}
				if( gib )
				{
					const vec3_t pos = { 1664.0f, 624.0f, -40.0f }, size = { 256.0f, 256.0f, 128.0f }, dir = { 0.0f, 0.0f, 60.0f };

					R_BreakModel( pos, size, dir, 200.0f, 4.0f, 40, gib, BREAK_METAL );
				}
			}
			/* step 4 said again at the heavy half's start: the sampled
			   run's "play" is then frames 251-500 alone (the runner marks
			   the samples at each step line) */
			if( frames + 1u == RP_WALK_WINDOW && !RP_Parm( "-rpcalm" ))
				fprintf( stderr, "rp-step: 4/5 The cascade's|heavy half: frames|251 to 500.\n" );
			/* ref_rp's counts reported at frames 250 and 480: the second
			   covers the heavy half alone (the run quits at 500, before a later one) */
			if( frames + 1u == RP_WALK_WINDOW || frames + 20u == 2u * RP_WALK_WINDOW )
			{
				extern unsigned rp_direct_count[4];

				Cvar_SetValue( "rp_report", 1.0f );
				/* ADR-0040 step 7a's counts since the last line */
				fprintf( stderr, "rp-direct: %u states passed on the block compare, %u delta-written; physics lists %u built, %u kept\n",
					rp_direct_count[0], rp_direct_count[1], rp_direct_count[2], rp_direct_count[3] );
				memset( rp_direct_count, 0, sizeof( rp_direct_count ));
			}
			/* the run ends at one game frame, so two kits' end pictures
			   (the 2700G's and the software's) show the same moment */
			if( ++frames >= 2u * RP_WALK_WINDOW )
				why = "the cascade's|500 frames are done";
			else if( frames >= RP_WALK_WINDOW && RP_Parm( "-rpcalm" ))
				why = "the cascade's|calm frames are done";
			/* -rpcascademid (2026-11-18: "Mid-cascade shots"): the run ends at
			   frame 300, the debris falling, so the end picture shows
			   the debris's shading (options A and B judged against the
			   plain kit at the same game frame) */
			else if( frames >= RP_WALK_WINDOW + 50u && RP_Parm( "-rpcascademid" ))
				why = "the cascade's|frame 300: a|picture mid-cascade";
		}
	}
	/*
	R329 (2026-11-18): -rpfight on c2a5f (Surface Tension's 19 soldiers, 4
	alien slaves and an alien grunt, as the map places them), the cascade's
	way: the fixed step and seed, the player put among them (god, noclip,
	every weapon, the MP5 in hand) and firing from 4 s of game time, so the
	map's own soldiers and aliens fight; scored from the first shot, frames
	1-250 and 251-500 ("rp-fight: frames..."), ending at frame 500.
	*/
	if( state == 1 && RP_Parm( "-rpfight" ))
	{
		static double game0 = -1.0;
		static int    stage;
		double        ms;

		if( game0 < 0.0 && CL_Active( ))
			game0 = cl.time;
		ms = game0 < 0.0 ? 0.0 : ( cl.time - game0 ) * 1000.0;
		if( stage == 0 && ms > 2000.0 )
		{
			stage = 1;
			/* beside the soldiers at 402 339 -1805 and 368 305 -1806, above
			   the floor, facing the ones to the south-east (416 -156, 982
			   -574, 1024 -624) */
			/* -rpdecalshot (R352's check): from the map's own start, no
			   move: the shots land on what is ahead, their decals in view */
			if( RP_Parm( "-rpdecalshot" ))
				Cbuf_AddText( "sv_cheats 1\ngod\nimpulse 101\n" );
			/* -rpfloorshot (R352): the fight's spot looking 50 degrees down,
			   so the shots' holes land on the floor some 100 units ahead,
			   large in -rpshots' pictures */
			else if( RP_Parm( "-rpfloorshot" ))
				Cbuf_AddText( "sv_cheats 1\ngod\nimpulse 101\nnoclip\nrp_setpos 450 400 -1730 50 -60\n" );
			else
			{
				/* R428 (run 428c: the fight's own spot sends ~180 model
				   triangles a frame, its soldiers around and behind):
				   -rpstart x,y,z,pitch,yaw puts the same fixed fight where
				   a crowd is in view (run 381a's c2a5f entrance) */
				char start[64], cmd[128];

				if( Sys_GetParmFromCmdLine( "-rpstart", start ))
				{
					for( char *c = start; *c; c++ )
						if( *c == ',' )
							*c = ' ';
				}
				else
					Q_strncpy( start, "450 400 -1730 10 -60", sizeof( start ));
				Q_snprintf( cmd, sizeof( cmd ), "sv_cheats 1\ngod\nimpulse 101\nnoclip\nrp_setpos %s\n", start );
				Cbuf_AddText( cmd );
			}
		}
		else if( stage == 1 && ms > 4000.0 )
		{
			stage = 2;
			fprintf( stderr, "rp-fight: firing from %u ms of game time\n", (unsigned)ms );
			/* the MP5 taken now: impulse 101 gave it two seconds ago (the
			   weapons arrive after the impulse, so a selection in the same
			   breath found none: run 130 held the hornet gun) */
			Cbuf_AddText( "weapon_9mmAR\n+attack\n" );
			/* R360 (-rpflash): the flashlight on through the fight, as the user
			   plays (its light relights the walls in its cone every frame) */
			if( RP_Parm( "-rpflash" ))
				Cbuf_AddText( "give item_suit\nwait\nimpulse 100\n" );
		}
		else if( stage == 2 )
		{
			static uint32_t frames;

			RP_ScoreAs( "rp-fight" );
			if( frames + 1u == RP_WALK_WINDOW )
				fprintf( stderr, "rp-step: 4/5 The fight's|second half: frames|251 to 500.\n" );
			if( frames + 1u == RP_WALK_WINDOW || frames + 20u == 2u * RP_WALK_WINDOW )
				Cvar_SetValue( "rp_report", 1.0f );
			/* -rpcombo (2026-11-22): one hands-free run for three questions: the
			   fight's first half with the decals the old way and its second
			   with them as polygons (rp_decal 1 from frame 251; each half's
			   own report), and a save by name and the autosave 30 frames
			   before the end (run 318w's out of memory was at an autosave) */
			if( RP_Parm( "-rpcombo" ))
			{
				if( frames + 1u == RP_WALK_WINDOW )
				{
					fprintf( stderr, "rp-fight: -rpcombo: the decals as polygons from here (rp_decal 1)\n" );
					Cvar_SetValue( "rp_decal", 1.0f );
				}
				if( frames + 30u == 2u * RP_WALK_WINDOW )
				{
					fprintf( stderr, "rp-save: -rpcombo: a save by name and the autosave asked for\n" );
					Cbuf_AddText( "save rptest\nautosave\n" );
				}
			}
			/* -rpshots (R352: run 323's red patch was in the end shot, the
			   frame drawn both ways, where the second half's reports drew no
			   decal at all): the 2700G's own picture of four ordinary frames
			   of the fight, two in each half, with every decal polygon of
			   those frames logged (rp_shot 1: ref_rp writes shot-N.565) */
			if(( RP_Parm( "-rpshots" ) || RP_Parm( "-rpdecalshot" ) || RP_Parm( "-rpfloorshot" )) && ( frames + 1u == 120u || frames + 1u == 240u || frames + 1u == 380u || frames + 1u == 490u ))
				Cvar_SetValue( "rp_shot", 1.0f );
			/* -rpshots' menu (the photo, run 318: the HUD's flashlight icon as two
			   pale boxes with the menu up, its animated banner swapping 534
			   KiB pictures through video memory): the menu opened at frame
			   400, its picture at 430, closed at 450 */
			if( RP_Parm( "-rpshots" ) && ( frames + 1u == 400u || frames + 1u == 450u ))
				Cbuf_AddText( "togglemenu\n" );
			if( RP_Parm( "-rpshots" ) && frames + 1u == 430u )
				Cvar_SetValue( "rp_shot", 1.0f );
			/* the ammunition topped up every 100 frames (impulse 101), so
			   the MP5 never runs dry */
			if( frames % 100u == 99u )
				Cbuf_AddText( "impulse 101\n" );
			if( ++frames >= 2u * RP_WALK_WINDOW )
				why = "the fight's|500 frames are done";
		}
	}
	/* -rpplay (2026-11-19): the fight's map and place with every weapon and
	   god mode, then the player's own hands (no script, no frame limit,
	   real time: the scenes' fixed step is not set), the ammunition
	   topped up every 20 s; the run ends at -rpend or by the menu's
	   quit */
	if( state == 1 && RP_Parm( "-rpplay" ))
	{
		static double game0 = -1.0, topped;
		static int    stage;
		double        ms;

		if( game0 < 0.0 && CL_Active( ))
			game0 = cl.time;
		ms = game0 < 0.0 ? 0.0 : ( cl.time - game0 ) * 1000.0;
		if( stage == 0 && ms > 2000.0 )
		{
			char start[64], cmd[128];

			stage = 1;
			/* R425 (the user, no more 10-minute plays): -rpstart
			   x,y,z,pitch,yaw puts the player there instead of the
			   fight's spot */
			if( Sys_GetParmFromCmdLine( "-rpstart", start ))
			{
				for( char *c = start; *c; c++ )
					if( *c == ',' )
						*c = ' ';
			}
			else
				Q_strncpy( start, "450 400 -1730 10 -60", sizeof( start ));
			Q_snprintf( cmd, sizeof( cmd ), "sv_cheats 1\ngod\nimpulse 101\nrp_setpos %s\n", start );
			Cbuf_AddText( cmd );
		}
		else if( stage == 1 && ms > 4000.0 )
		{
			stage = 2;
			topped = ms;
			/* -rpsnark (2026-11-19: the snark in the hand looked wrong in run
			   273): held from the start, for its end picture */
			Cbuf_AddText( RP_Parm( "-rpsnark" ) ? "weapon_snark\n" : "weapon_9mmAR\n" );
			fprintf( stderr, "rp-play: the player's own from %u ms of game time\n", (unsigned)ms );
		}
		else if( stage == 2 )
		{
			RP_ScoreAs( "rp-play" );
			if( ms - topped > 20000.0 )
			{
				topped = ms;
				Cbuf_AddText( "impulse 101\n" );
			}
		}
	}
	/* R321's check (-rpcam x,y,z,pitch,yaw): the player put at one spot
	   facing one way, held there (noclip), so the end frame shows it */
	{
		static int cam_done;
		char       cam[64];

		/* -rpsuit (kit 75's run: a map started on its own, such as c1a0e,
		   gives no HEV suit, so its scripted doors stay shut): the suit
		   given once the map plays */
		static int suit_done;

		/* -rpsavetest (run 318w: out of memory at an autosave; run 319w's walk
		   came to no save): a save by name and the autosave, 20 s into the
		   play, so a hands-free run proves a save on the X51v */
		{
			static int save_done;

			if( state == 1 && !save_done && now - played_from > 20000000u && RP_Parm( "-rpsavetest" ))
			{
				save_done = 1;
				fprintf( stderr, "rp-save: -rpsavetest: a save by name and the autosave asked for\n" );
				Cbuf_AddText( "save rptest\nautosave\n" );
			}
		}
		if( state == 1 && !suit_done && now - played_from > 2000000u && RP_Parm( "-rpsuit" ))
		{
			suit_done = 1;
			Cbuf_AddText( "sv_cheats 1\ngive item_suit\n" );
		}
		if( state == 1 && !cam_done && now - played_from > 2000000u && Sys_GetParmFromCmdLine( "-rpcam", cam ))
		{
			char cmd[128];

			cam_done = 1;
			for( char *c = cam; *c; c++ )
				if( *c == ',' )
					*c = ' ';
			Q_snprintf( cmd, sizeof( cmd ), "sv_cheats 1\nnoclip\nrp_setpos %s\n", cam );
			Cbuf_AddText( cmd );
		}
		/* R352 after run 332 (-rpcamsweep x,y,z,pitch,yaw; the runner
		   switches the TA's epsilon at 78 s on its clock for it): the held camera turned 45 degrees every
		   3 s from 6 s into the play, the 2700G's picture taken 1.5 s after
		   each turn (shot-N.565), eight headings, then the same eight again
		   from 45 s of play (the runner's -rpeps switch set before it, on its own clock): the far walls' ribs at each
		   heading under Dell's TA epsilon and under ours */
		if( state == 1 && now - played_from > 2000000u && RP_Parm( "-rpcamsweep" ))
		{
			static int   step = -1, shot = -1, have;
			static float base[5];
			const uint64_t t = now - played_from;

			if( !have && Sys_GetParmFromCmdLine( "-rpcamsweep", cam ))
			{
				for( char *c = cam; *c; c++ )
					if( *c == ',' )
						*c = ' ';
				have = sscanf( cam, "%f %f %f %f %f", &base[0], &base[1], &base[2], &base[3], &base[4] ) == 5 ? 1 : -1;
			}
			for( int k = step + 1; k < 16 && have == 1; k++ )
			{
				uint64_t t0 = (uint64_t)( k < 8 ? 6 + 3 * k : 45 + 3 * ( k - 8 )) * 1000000u;
				char     cmd[96];

				if( t < t0 )
					break;
				step = k;
				Q_snprintf( cmd, sizeof( cmd ), "%srp_setpos %.0f %.0f %.0f %.0f %.0f\n", k == 0 ? "sv_cheats 1\nnoclip\n" : "", base[0], base[1], base[2], base[3], base[4] + 45.0f * ( k & 7 ));
				Cbuf_AddText( cmd );
				fprintf( stderr, "rp-sweep: heading %d of 8 (%s), yaw %.0f\n", ( k & 7 ) + 1, k < 8 ? "Dell's epsilon" : "-rpeps", base[4] + 45.0f * ( k & 7 ));
			}
			if( step >= 0 && shot < step && t >= (uint64_t)( step < 8 ? 6 + 3 * step : 45 + 3 * ( step - 8 )) * 1000000u + 1500000u )
			{
				shot = step;
				Cvar_SetValue( "rp_shot", 1.0f );
			}
		}
	}
	if( why )
		; /* the cascade's frames are done */
	else if( state == 1 && end && now - played_from >= (uint64_t)end * 1000000u )
		why = "its time of play|is over";
	else if( limit && now >= (uint64_t)limit * 1000000u )
		why = "the run's time|limit is reached";
	if( !why )
		return;

	state = 2;
	fprintf( stderr, "rp-step: 5/5 Ending by itself:|%s.|The engine shuts|down, then back to|the loader.\n", why );
	/* R425: ref_rp writes each second's heaviest scene by kind (the
	   both-ways frame below or the frames before the quit) */
	Cvar_SetValue( "rp_partsave", 1.0f );
	/* R356 (run 315: the both-ways frame's software pass faulted in
	   R_RenderFace after the play was over): a played run (-rpplay) ends
	   without that frame until R356 is fixed, so the play never ends in
	   a fault; the test runs keep it */
	if( RP_Parm( "-rpendshot" ) && !RP_Parm( "-rpplay" ) && Cvar_VariableValue( "rp_gpu" ) == 1.0f )
	{
		Cvar_SetValue( "rp_both", 1.0f );
		asked = now;
		state = 3;
		return;
	}
	asked = now;
	state = 4;
}

/* R570: the game recorded beside the OS's screen recording. With
   `-rpdemo <name>` (the OS's recorder was running when the game started)
   the engine's own demo, a few KB a second of the server's messages, is
   recorded from each map's first live frame: `record <name>` the first
   time the client turns active, `record <name>-<n>` after a level change
   that stopped it. One ask per active span, so a refusal (no level header
   spooled yet, a demo playing) is said once in the console, not every
   frame. The file goes to the card as it grows (the port's streamed
   `.dem` files, ports/sys/src/files.rs), never whole in RAM. */
static void RP_DemoKeep( void )
{
	static int looked, asked, part;
	static char name[64];

	if( !looked )
	{
		looked = 1;
		if( !Sys_GetParmFromCmdLine( "-rpdemo", name ))
			name[0] = 0;
	}
	if( !name[0] )
		return;
	if( cls.state != ca_active )
	{
		asked = 0;
		return;
	}
	if( asked || cls.demorecording || cls.demoplayback )
		return;
	asked = 1;
	if( part == 0 )
		Cbuf_AddText( va( "record %s\n", name ));
	else
		Cbuf_AddText( va( "record %s-%d\n", name, part ));
	part++;
}

/* R570 (b): the game's span in the recording's video. The demo (RP_DemoKeep's
   `.dem`, a few KB a second) played back through this same X51v image in
   the emulator, frame by frame: `-rpdemoshots <name>` plays `<name>.dem`,
   then `<name>-1.dem` and on while they are on the card (a level change
   starts a new part), at a fixed 1/30 s of game time a frame (the engine's
   `host_framerate`, as the walk: the video's 30 fps, every frame the same
   whatever the PC's speed). After each frame is drawn (the 2700G idle, the
   picture on the screen) the line `rp-demoshot: N` is logged and the game
   waits for a key: the PC reads the screen (QEMU's screendump, the pixels
   as the panel shows them) and presses one, so no frame is missed or taken
   twice. `rp-demoshot: end N` and a quit after the last part. Rule 0: the
   vendor way is a screen recorder on the device (the frame cost the user
   refused, R293); a PC replay engine would be a second renderer that only
   looks like ours; this is our renderer's own pixels, at no cost on the
   X51v. */
#define RP_SHOT_STEP "0.0333333"
/* the clock that steps 1/30 s a frame (sys_rp.c: host_framerate is
   skipped while a demo plays) */
void RP_ShotClockStart( void );
void RP_ShotClockStep( void );

/* R620: a render split across emulators, each a slice of the frames:
   `-rpdemofrom F` plays frames before F at the same 1/30 s step without
   drawing them (`r_norefresh`, no screen read, no key), and `-rpdemoto T`
   ends after frame T. The random seed is set again each frame from its
   number, so a frame's effects depend on its number and the demo, not on
   how many frames before it were drawn (the PC starts each slice a
   couple of seconds early and checks its frames meet the slice before
   it exactly). */
static uint RP_ShotParm( const char *name )
{
	char v[16];
	int  k;

	if( !Sys_GetParmFromCmdLine( name, v ))
		return 0;
	k = Q_atoi( v );
	/* the PC's own argument, kept in range all the same (ADR-0039 rule
	   10): an hour of frames at most */
	return k > 0 && k <= 30 * 3600 ? (uint)k : 0;
}

static int RP_DemoShots( void )
{
	static int  on = -1, playing, part;
	static uint n, from, to;
	static char base[64];
	struct rp_event ev;

	if( on < 0 )
	{
		on = Sys_GetParmFromCmdLine( "-rpdemoshots", base ) && base[0];
		if( on )
		{
			from = RP_ShotParm( "-rpdemofrom" );
			to = RP_ShotParm( "-rpdemoto" );
			if( from > 1 )
				Cvar_Set( "r_norefresh", "1" );
			COM_SetRandomSeed( 0x5EED );
			Cvar_Set( "host_framerate", RP_SHOT_STEP );
			/* no frame held back by the frame limit: 1/30 s is a
			   frame whatever a saved config's fps_max (0: the soft
			   most) */
			Cvar_Set( "fps_max", "0" );
			RP_ShotClockStart( );
			Cbuf_AddText( va( "playdemo %s\n", base ));
			fprintf( stderr, "rp-demoshot: playing %s at %s s a frame\n", base, RP_SHOT_STEP );
		}
	}
	if( !on )
		return 0;
	/* one step of the game's clock a frame, loading frames too (the
	   engine reads the clock once before this call, so the next frame
	   sees 1/30 s more) */
	RP_ShotClockStep( );
	if( !cls.demoplayback )
	{
		if( playing )
		{
			char next[80], file[84];

			Q_snprintf( next, sizeof( next ), "%s-%d", base, part + 1 );
			Q_snprintf( file, sizeof( file ), "%s.dem", next );
			playing = 0;
			if( FS_FileExists( file, false ))
			{
				part++;
				fprintf( stderr, "rp-demoshot: on to %s\n", next );
				Cbuf_AddText( va( "playdemo %s\n", next ));
			}
			else
			{
				fprintf( stderr, "rp-demoshot: end %u\n", n );
				Cbuf_AddText( "quit\n" );
				on = 0;
			}
		}
		return 1;
	}
	playing = 1;
	if( cls.state != ca_active || !in_rp.open )
		return 1;
	/* the frame just played (drawn or not) */
	++n;
	COM_SetRandomSeed( 0x5EED + (int)n );
	if( n + 1 < from )
		return 1;
	if( n + 1 == from )
	{
		/* the next frame is the slice's first: drawn */
		Cvar_Set( "r_norefresh", "0" );
		return 1;
	}
	if( to && n > to )
	{
		fprintf( stderr, "rp-demoshot: end %u\n", n - 1 );
		Cbuf_AddText( "quit\n" );
		on = 0;
		return 1;
	}
	// the last frame drawn whole and shown
	rp_gfx_wait( );
	/* R626: the state a slice may start without, beside each frame, so a
	   slice's first frames can be set against slice 0's same frames: the
	   light styles' values (hashed), the screen fade, the client's clock */
	{
		uint32_t h = 2166136261u;
		int      k;

		for( k = 0; k < MAX_LIGHTSTYLES; k++ )
			h = ( h ^ (uint32_t)ref.dllFuncs.RefGetParm( PARM_LIGHTSTYLEVALUE, k )) * 16777619u;
		fprintf( stderr, "rp-demostate: %u styles %08x fade %d %d %.3f %.3f time %.4f\n", n, h,
			clgame.fade.fadealpha, clgame.fade.fadeFlags, (double)clgame.fade.fadeEnd,
			(double)clgame.fade.fadeReset, cl.time );
	}
	fprintf( stderr, "rp-demoshot: %u\n", n );
	/* a press left over from the frame before (the harness's second
	   press, a first one seen late) never advances this one unread */
	rp_time_us( );
	while( rp_input_poll( &ev ) == 1 )
		;
	/* rp_time_us() reads the pad (an event comes only through it) and
	   is the game's sign of life to the OS (the first try, 2026-12-07:
	   polling alone never saw the key, "not responding") */
	for( ;; )
	{
		rp_time_us( );
		if( rp_input_poll( &ev ) == 1 && ev.type == RP_EV_KEY && ev.down )
			break;
	}
	return 1;
}

/*
R925: a Bluetooth controller (2026-12-20), its state from the OS's
handover read each frame, as the engine's own PS4 backend feeds it
(platform/ps4): the sticks and triggers as the joystick's axes (the left
stick moves, the right looks; the triggers press R2 and L2 past their
threshold), the buttons as keys of their own (K_AUX7 and up: the X51v's
buttons are AUX1-6), bound in rp_binds.cfg and remappable. In a menu or
the console the D-pad is the arrows, Cross Enter and Circle or Options
Escape.
*/
static const struct { uint32_t bit; int key; } rp_pad_keys[] =
{
	{ 0,  K_PADDLE3_BUTTON }, // Square: reload
	{ 1,  K_PADDLE1_BUTTON }, // Cross: jump
	{ 2,  K_PADDLE2_BUTTON }, // Circle: duck
	{ 3,  K_PADDLE4_BUTTON }, // Triangle: use
	{ 4,  K_MISC_BUTTON },    // L1: the weapon before
	{ 5,  K_MISC2_BUTTON },   // R1: the next weapon
	{ 8,  K_BACK_BUTTON },    // Share: the scores
	{ 9,  K_ESCAPE },         // Options: the menu
	{ 10, K_LSTICK },         // L3: walk
	{ 11, K_RSTICK },         // R3: the flashlight
	{ 12, K_MODE_BUTTON },    // PS
	{ 13, K_TOUCHPAD },       // the touchpad
};

static struct
{
	qboolean seen;      // a controller answered (logged once)
	uint32_t buttons;   // the keys held down for it, a bit each
	int hat_key;        // the D-pad's key held, or 0
	short axes[MAX_AXES];
} rp_pad;

static void RP_PadKey( int key, qboolean down )
{
	// a menu or the console: Cross Enter, Circle Escape
	if( cls.key_dest != key_game )
	{
		if( key == K_PADDLE1_BUTTON ) key = K_ENTER;
		else if( key == K_PADDLE2_BUTTON ) key = K_ESCAPE;
	}
	Key_Event( key, down );
}

static void RP_PadAxis( engineAxis_t axis, short v )
{
	if( rp_pad.axes[axis] == v )
		return;
	rp_pad.axes[axis] = v;
	Joy_AxisMotionEvent( axis, v );
}

static void RP_Pad( void )
{
	struct rp_pad p;
	size_t i;
	int hat_key = 0;

	if( rp_pad_read( &p ) != 1 )
		return;
	if( !rp_pad.seen )
	{
		rp_pad.seen = true;
		fprintf( stderr, "in_rp: a controller (R925): the sticks, triggers and buttons read\n" );
	}
	for( i = 0; i < ARRAYSIZE( rp_pad_keys ); i++ )
	{
		uint32_t m = 1u << rp_pad_keys[i].bit;
		qboolean down = ( p.buttons & m ) != 0;

		if( down != (( rp_pad.buttons & m ) != 0 ))
		{
			RP_PadKey( rp_pad_keys[i].key, down );
			rp_pad.buttons ^= m;
		}
	}
	// the D-pad: its four directions (a diagonal is its nearer one)
	if( p.hat < 8 )
	{
		static const int game[4] = { K_DPAD_UP, K_DPAD_RIGHT, K_DPAD_DOWN, K_DPAD_LEFT };
		static const int menu[4] = { K_UPARROW, K_RIGHTARROW, K_DOWNARROW, K_LEFTARROW };
		int d = (( p.hat + 1 ) / 2 ) % 4;

		hat_key = cls.key_dest == key_game ? game[d] : menu[d];
	}
	if( hat_key != rp_pad.hat_key )
	{
		if( rp_pad.hat_key )
			Key_Event( rp_pad.hat_key, false );
		if( hat_key )
			Key_Event( hat_key, true );
		rp_pad.hat_key = hat_key;
	}
	RP_PadAxis( JOY_AXIS_SIDE, (short)bound( -32768, ( p.axes[0] - 128 ) * 256, 32767 ));
	RP_PadAxis( JOY_AXIS_FWD, (short)bound( -32768, ( p.axes[1] - 128 ) * 256, 32767 ));
	RP_PadAxis( JOY_AXIS_YAW, (short)bound( -32768, ( p.axes[2] - 128 ) * 256, 32767 ));
	RP_PadAxis( JOY_AXIS_PITCH, (short)bound( -32768, ( p.axes[3] - 128 ) * 256, 32767 ));
	RP_PadAxis( JOY_AXIS_LT, (short)( p.axes[4] * 32767 / 255 ));
	RP_PadAxis( JOY_AXIS_RT, (short)( p.axes[5] * 32767 / 255 ));
}

void Platform_RunEvents( void )
{
	struct rp_event ev;

	RP_MemoryLog();
	RP_End();
	RP_DemoKeep();

	/* the touch keys while a game is played (not the menu or console) and
	   the player has the HEV suit (2026-11-17: only once the suit is on,
	   as the game's own HUD: its WEAPON_SUIT bit, 31, in the weapons the
	   server sends; the flashlight is the suit's too): ref_rp draws them
	   by this cvar, the touch tests them by it */
	{
		int suit = ( (unsigned)cl.frames[cl.parsecountmod].clientdata.weapons >> 31 ) & 1;
		int on = cls.state == ca_active && cls.key_dest == key_game && suit;

		if( on != in_rp.keys_on )
		{
			in_rp.keys_on = on;
			Cvar_SetValue( "rp_touchkeys", (float)on );
			if( !on && in_rp.touch_key )
			{
				Key_Event( in_rp.touch_key, false );
				in_rp.touch_key = 0;
			}
		}
	}

	if( !in_rp.open )
	{
		// the hold (2026-11-15): the D-pad under the left thumb, so the
		// device's top edge is at the player's right
		if( rp_input_open( RP_TURN_RIGHT ) != 0 )
			return;
		in_rp.open = true;
	}
	/* R570 (b): a demo played for the video's frames takes no input but
	   the PC's key after each frame */
	if( RP_DemoShots( ))
	{
		while( rp_input_poll( &ev ) == 1 )
			;
		return;
	}

	RP_Pad( );

	while( rp_input_poll( &ev ) == 1 )
	{
		if( ev.type == RP_EV_KEY )
		{
			static uint32_t seen; // each button's first press, logged once (runs 35-38)

			if( ev.down && ev.code < 32 && !( seen & ( 1u << ev.code )))
			{
				seen |= 1u << ev.code;
				fprintf( stderr, "in_rp: button %d pressed first, the engine's key %d (%s)\n", ev.code,
					ev.code < ARRAYSIZE( rp_keys ) ? rp_keys[ev.code] : 0,
					ev.code < ARRAYSIZE( rp_keys ) && rp_keys[ev.code] ? Key_KeynumToString( rp_keys[ev.code] ) : "none" );
			}
			if( ev.code < ARRAYSIZE( rp_keys ) && rp_keys[ev.code] )
				Key_Event( rp_keys[ev.code], ev.down );
		}
		else if( ev.type == RP_EV_SYS && ev.code == RP_SYS_QUIT )
		{
			/* R570: Power held 3 s. The OS asks before it takes the way
			   back (8 s later), so the demo recorded beside the screen
			   recording is stopped here, its head and name written, and
			   the engine quits as from its menu (settings saved) */
			fprintf( stderr, "in_rp: the OS asks the game to end (Power held): %s, then quit\n",
				cls.demorecording ? "the demo stopped" : "no demo recording" );
			if( cls.demorecording )
				Cbuf_AddText( "stop\n" );
			Cbuf_AddText( "quit\n" );
		}
		else if( ev.type == RP_EV_PEN )
		{
			/* a touch key: its engine key down while the stylus stays,
			   no look and no MOUSE1 (the flashlight's C_BUTTON, the
			   second fire's Z_BUTTON: bound in rp_binds.cfg, remappable) */
			if( ev.code == RP_PEN_DOWN && in_rp.keys_on && !in_rp.touch_key )
			{
				int k = RP_TouchKeyAt( ev.x, ev.y );

				if( k >= 0 )
				{
					in_rp.touch_key = k == 0 ? K_C_BUTTON : K_Z_BUTTON;
					Key_Event( in_rp.touch_key, true );
					continue;
				}
			}
			if( in_rp.touch_key )
			{
				if( ev.code == RP_PEN_UP )
				{
					Key_Event( in_rp.touch_key, false );
					in_rp.touch_key = 0;
				}
				continue;
			}
			if( ev.code == RP_PEN_MOVE && in_rp.pen_down )
			{
				in_rp.dx += ev.x - in_rp.x;
				in_rp.dy += ev.y - in_rp.y;
			}

			in_rp.x = ev.x;
			in_rp.y = ev.y;

			/* R351 (2026-11-21): the menu's cursor goes where the stylus is
			   before the press reaches it. The engine asks the platform for
			   a mouse position every frame (IN_MouseMove:
			   Platform_GetMousePos, then UI_MouseMove), and a platform
			   without a mouse answers (0, 0): every tap clicked the
			   screen's corner. Rule 0: a mouse port would keep a cursor and
			   report it; a touch screen has no cursor between touches, so
			   ours tells the menu the touch's own place (as the engine's
			   touch layer does for a finger, in_touch.c) and the press that
			   follows lands on the control under the stylus; a drag moves
			   it too (the sliders). */
			if( cls.key_dest == key_menu )
				UI_MouseMove( ev.x, ev.y );
			if( ev.code != RP_PEN_MOVE && RP_Parm( "-rptaplog" ))
				fprintf( stderr, "rp-tap: pen %s at %d,%d; the keys go to %s; volume %.2f\n", ev.code == RP_PEN_DOWN ? "DOWN" : "UP",
					ev.x, ev.y, cls.key_dest == key_menu ? "the menu" : cls.key_dest == key_game ? "the game" : "the console or a message",
					Cvar_VariableValue( "volume" ));

			if( ev.code == RP_PEN_MOVE )
				in_rp.moves++;
			if( ev.code == RP_PEN_DOWN )
			{
				in_rp.pen_down = true;
				in_rp.moves = in_rp.frames = in_rp.still = in_rp.most = in_rp.path = 0;
				Key_Event( K_MOUSE1, true );
			}
			else if( ev.code == RP_PEN_UP )
			{
				static int said;

				in_rp.pen_down = false;
				Key_Event( K_MOUSE1, false );
				/* R355's measure (-rppenlog): the stroke as the game got it
				   (the runner's own line says how the pad was read) */
				if( said < 160 && RP_Parm( "-rppenlog" ) && ( said < 40 || in_rp.frames > 40 ))
				{
					said++;
					fprintf( stderr, "rp-pen: a stroke as the game got it: %d frames, %d of them with no move, %d moves, %d pixels of path, the largest move in one frame %d pixels\n",
						in_rp.frames, in_rp.still, in_rp.moves, in_rp.path, in_rp.most );
				}
			}
		}
	}
}

/*
How far the stylus was dragged since the last call, as a mouse's movement.
*/
void Platform_MouseMove( float *x, float *y )
{
	if( x ) *x = (float)in_rp.dx;
	if( y ) *y = (float)in_rp.dy;

	if( in_rp.pen_down )
	{
		int step = abs( in_rp.dx ) > abs( in_rp.dy ) ? abs( in_rp.dx ) : abs( in_rp.dy );

		in_rp.frames++;
		in_rp.still += step == 0;
		in_rp.path += step;
		if( step > in_rp.most )
			in_rp.most = step;
	}

	in_rp.dx = in_rp.dy = 0;
}

void Platform_EnableTextInput( qboolean enable, int x, int y, int w, int h )
{
	// no keyboard: the OS's on-screen one is not open to a game yet
}
