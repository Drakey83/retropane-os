/*
sys_rp.c - RetroPane OS (Dell Axim X51v): the clock, sleeping, where the engine is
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
#include "platform/platform.h"
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <stdlib.h>
#include <retropane.h>

/*
The engine's clock is a double of seconds. The port layer's is whole
microseconds (exact, from the PXA270's counter): one conversion and one
multiply in software floating point a call, where the POSIX backend pays
a kernel call and two of each. Reading it also wakes the sound's mixer
and reads the buttons if their time has come.
*/
/*
R570 (b), the video's frames (in_rp.c, RP_DemoShots): a demo played for a
recording's video steps the game exactly 1/30 s a frame. The engine's own
way, `host_framerate`, is skipped while a demo plays (host.c,
Host_FilterTime: "allow only ... while demos are not active"), and the
playback reads the demo's messages by the host's clock (cl_demo.c,
CL_GetDemoPlaybackClock): in the emulator that clock ran about 1.5 s a
frame while the PC read each screen, so os-0012's demo (38.4 s on c0a0,
23.2 s on c0a0a, its own message times) gave 685 frames, the first map
rushed through. Rule 0: the vendor's playback paces by the real clock and
a GoldSrc movie capture leans on host_framerate; ours makes the clock
itself a frame count while the video's frames are made (one step a frame,
from Platform_RunEvents, which the engine calls once before each frame),
so every frame is 1/30 s of game time whatever the machine's speed, with
no change to the engine. Whole microseconds, frames * 1000000 / 30, so the
steps never drift. The real clock is still read, for the pad, the mixer
and the OS's sign of life.
*/
static int      rp_shot_clock;
static uint64_t rp_shot_base, rp_shot_frames;
static uint32_t rp_shot_rate = 30; // frames a second of game time

void RP_ShotClockStart( void )
{
	rp_shot_base = rp_time_us();
	rp_shot_frames = 0;
	rp_shot_clock = 1;
}

/* the taped run's clock (tape_rp.c): the same frame-count clock at `hz`
   frames a second; 32 makes each step 31250 us, whole and exact */
void RP_ShotClockStartAt( uint32_t hz )
{
	rp_shot_rate = hz;
	RP_ShotClockStart( );
}

void RP_ShotClockStep( void )
{
	if( rp_shot_clock )
		rp_shot_frames++;
}

double Platform_DoubleTime( void )
{
	uint64_t now = rp_time_us();

	if( rp_shot_clock )
		now = rp_shot_base + rp_shot_frames * 1000000u / rp_shot_rate;
	return (double)now * 0.000001;
}

/*
The port layer has no call to sleep yet (a program is the only thing
running; idling the CPU until an interrupt is the OS's to offer): the
time is waited out on the clock, which keeps the sound fed meanwhile.
*/
void Platform_Sleep( int msec )
{
	uint64_t until = rp_time_us() + (uint64_t)( msec > 0 ? msec : 0 ) * 1000u;

	while( rp_time_us() < until )
		;
}

void Platform_ShellExecute( const char *path, const char *parms )
{
	// no other program to hand a path to
}

platform_orientation_t Platform_GetDisplayOrientation( void )
{
	// the game owns the whole screen turned on its side (see vid_rp.c)
	return ORIENTATION_LANDSCAPE;
}

qboolean Platform_CheckLibraryDirectDependency( const byte *data, size_t size, const char *depname )
{
	return false;
}

/*
whereami.c (the path of the running program) is left out of the build: a
RetroPane program has no path of its own, the game's folder is found by
the port layer: Ports/valve (the owner, 2026-11-15: every port's files
under Ports at the root), on the internal flash, then the SD card, then
the CF card. The engine takes its base folder from XASH3D_BASEDIR.
*/
int wai_getExecutablePath( char *out, int capacity, int *dirname_length )
{
	return -1;
}

int wai_getModulePath( char *out, int capacity, int *dirname_length )
{
	return -1;
}

/*
The engine's last words on a fatal error. There is no screen call in the
port layer yet, so they go where the engine's console goes (the serial
line of a test image); the port proper shows them on the screen before
Game Mode returns to the session. With -rpmemlist (in_rp.c) the engine's
memory pools are listed too, as they stand at the failure: an "out of
memory" then says who held it.
*/
void Platform_MessageBox( const char *title, const char *message, qboolean parentMainWindow )
{
	fprintf( stderr,
		"======================================\n"
		"%s: %s\n"
		"======================================\n", title, message );

	if( Sys_CheckParm( "-rpmemlist" ))
		Cmd_ExecuteString( "memlist 64" );
}

/*
The engine's entry as a module (ADR-0039): the runner puts the module in
place, runs its constructors and calls this with the command line. The
game's files are the user's own, under Ports at the card's root (the
owner, 2026-11-15); a runner that knows better says so in XASH3D_BASEDIR.
The engine's own launcher (launcher.c's main) is not built: a module has
no main, the runner has.
*/
static void RP_ChangeGame( const char *progname )
{
	// one game a run: Game Mode starts another
}

int rp_module_main( int argc, char **argv )
{
	int i;

	// -rpbase <folder>: where the engine writes (its settings, saves, what
	// it downloads), apart from where the game's files are read from
	// (the engine's own -rodir <folder>). A test run on a shared card
	// writes only inside its own folder, the owner's game left as it is.
	for( i = 1; i + 1 < argc; i++ )
	{
		if( !strcmp( argv[i], "-rpbase" ))
		{
			mkdir( argv[i + 1], 0777 );
			setenv( "XASH3D_BASEDIR", argv[i + 1], 1 );
		}
	}
	setenv( "XASH3D_BASEDIR", "/Ports", 0 );
	return Host_Main( argc, argv, XASH_GAMEDIR, 0, RP_ChangeGame );
}
