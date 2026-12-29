/*
tape_rp.c - the taped Half-Life run (K13, R816; docs/research/hl-taped-run.md)

A run of the whole game made of segments, one a map visit, each a tape of
the moves made in it, replayed exactly. The way Half-Life's TAS tools make
a run repeat (Bunnymod XT's .hltas: the inputs frame by frame, at a fixed
frame time, each segment from a save), built into our engine:

- `-rptape`: recording, while the bot (`-rpbot`) plays. On each map entered
  the run saves (`rpt-NNN`) and loads that save at once; the segment's tape
  (`tapes/NNN.rpt` in the game folder) starts at the first frame after the
  load. A segment played alone (`+load rpt-NNN`) and the same segment in
  the whole run so start from the same load.
- `-rptapeplay`: the tapes played in order from segment `-rpfrom N` (0 when
  not given; `-rponly`: that one segment, then quit). The moves replace
  the client's own; the bot's commands (a put-on, god mode, a forced level
  change) are given at their frames.

Exact steps (bxt-rs's named desync fix, built in): while taping or
playing, the frame-count clock runs at 32 steps a second and the frame
time is set to 1/32 s itself (a double, exact in binary), never through
`host_framerate`'s float. The random numbers are reseeded every frame of a
segment from its number and the frame's, so what the client draws (or
doesn't, `r_norefresh`) never moves the server's numbers. Every 32 frames
the tape holds a hash of the player's place and the server's clock: a
replay that drifts says the frame. R435's load rule watches the wall clock,
so a taped run is given `-rpnoload` by the runner.

The file: "RPT3", the map, the player's state at frame 0, then records, little-endian: 'M' a frame's move as the
fields changed since the last (a mask, then those fields), 'C' a command,
'S' a sync hash and the values hashed, 'E' the segment's end and the map it went on to. Read as
it plays, 4 KB at a time (ADR-0039: never whole in RAM).
*/
#include "common.h"
#include "client.h"
#include "server.h"


#define TAPE_HZ     32
#define TAPE_STEP   ( 1.0 / TAPE_HZ )
#define TAPE_SYNC   32
#define TAPE_BUF    4096

void RP_ShotClockStartAt( uint32_t hz );
void RP_ShotClockStep( void );

enum { T_OFF, T_IDLE, T_WAIT_GONE, T_WAIT_BACK, T_RUN, T_DONE };

static struct
{
	int     mode;     // 0 off, 1 record, 2 play
	int     state;
	int     only;     // -rponly: the one segment, then quit
	int     seg;      // the segment's number
	uint32_t frame;   // frames since the segment's first
	char    map[32];
	char    saving[32];    // the map the segment's save was asked on
	file_t  *f;
	byte    buf[TAPE_BUF];
	int     len, at;  // play: bytes in buf, read so far; record: bytes in buf
	int     eof;
	usercmd_t last;   // the last move written or read
	int     drifted;
	int     rescue;   // -rptapeplay with -rpbot (the X51v's run): a drift hands the map to the bot
	int     bot;      // this segment's map is the bot's, from frame bot_at
	uint32_t bot_at;
	uint32_t drift_at; // -rptapedrift N: a drift made at frame N of each segment (the rescue's test)
	uint32_t trace_n;  // -rptapetrace N: the player's state at each of a segment's first N frames
	uint32_t dump_at;  // -rptapedump N: every entity's state at each traced frame from N on
	uint32_t cmds;     // moves run this frame (RP_TapeCmdSeed)
	uint32_t syncs, moves;
	uint32_t fixes;    // sync marks reconciled to the tape (T_Near)
	int     htype;    // play: the next record's type, read (-1: not yet)
	uint32_t hframe;  // and its frame
} tape;

/* ---- bytes ---- */

static void T_Flush( void )
{
	if( tape.f && tape.len )
		FS_Write( tape.f, tape.buf, tape.len );
	tape.len = 0;
}

static void T_Put( const void *p, int n )
{
	if( tape.len + n > TAPE_BUF )
		T_Flush( );
	memcpy( tape.buf + tape.len, p, n );
	tape.len += n;
}

static void T_PutU8( uint32_t v ) { byte b = (byte)v; T_Put( &b, 1 ); }
static void T_PutU16( uint32_t v ) { byte b[2] = { (byte)v, (byte)( v >> 8 ) }; T_Put( b, 2 ); }
static void T_PutU32( uint32_t v )
{
	byte b[4] = { (byte)v, (byte)( v >> 8 ), (byte)( v >> 16 ), (byte)( v >> 24 ) };
	T_Put( b, 4 );
}
static void T_PutF( float f ) { uint32_t v; memcpy( &v, &f, 4 ); T_PutU32( v ); }

static int T_Fill( void )
{
	if( tape.at < tape.len )
		return 1;
	if( tape.eof || !tape.f )
		return 0;
	tape.len = (int)FS_Read( tape.f, tape.buf, TAPE_BUF );
	tape.at = 0;
	if( tape.len <= 0 )
	{
		tape.len = 0;
		tape.eof = 1;
		return 0;
	}
	return 1;
}

static uint32_t T_GetU8( void ) { return T_Fill( ) ? tape.buf[tape.at++] : 0; }
static uint32_t T_GetU16( void ) { uint32_t a = T_GetU8( ); return a | ( T_GetU8( ) << 8 ); }
static uint32_t T_GetU32( void ) { uint32_t a = T_GetU16( ); return a | ( T_GetU16( ) << 16 ); }
static float T_GetF( void ) { uint32_t v = T_GetU32( ); float f; memcpy( &f, &v, 4 ); return f; }

/* the next record's type (its frame in tape.hframe), or -1 at the end;
   the record is taken with T_Take, its body read after */
static int T_Peek( void )
{
	if( tape.htype < 0 && T_Fill( ))
	{
		tape.htype = (int)T_GetU8( );
		tape.hframe = T_GetU32( );
	}
	return tape.htype;
}

static uint32_t T_Take( void )
{
	tape.htype = -1;
	return tape.hframe;
}

/* ---- the segment ---- */

static edict_t *T_Player( void )
{
	if( !svs.clients || !svs.clients[0].edict || svs.clients[0].state != cs_spawned )
		return NULL;
	return svs.clients[0].edict;
}

/* what a sync mark holds: the player's place, speed and health and the
   server's clock (RPT2: the values themselves, so a drift says which one
   moved, not only that the hash did) */
typedef struct
{
	float  at[3], vel[3], health;
	double time;
} mark_t;

/* a played mark near enough the tape's to be the same moment taken
   another way: the same frame and health, the player within a unit and
   2 units/s of it, the clock within 0.1 s. The X51v's eighth taped run
   (2026-12-23) drifted on 1-2 ulp of speed (ARM's float rounding against
   the PC's, c2a2d), half a unit of place (c1a1), and 0.03 s of clock on
   maps it went back to (c2a1b, c2a1), each the rest of its map left to
   the bot; c1a1a's 78 units and 85 units/s apart stay a drift */
static int T_Near( const mark_t *w, const mark_t *m )
{
	int k;

	if( w->health != m->health || fabs( w->time - m->time ) > 0.1 )
		return 0;
	for( k = 0; k < 3; k++ )
		if( fabsf( w->at[k] - m->at[k] ) > 1.0f || fabsf( w->vel[k] - m->vel[k] ) > 2.0f )
			return 0;
	return 1;
}

static void T_Mark( mark_t *m )
{
	edict_t *me = T_Player( );

	memset( m, 0, sizeof( *m ));
	if( me )
	{
		VectorCopy( me->v.origin, m->at );
		VectorCopy( me->v.velocity, m->vel );
		m->health = me->v.health;
	}
	m->time = sv.time;
}

/* the player at a segment's frame 0 (RPT3): the two ways into a segment (the
   recording's save and load inside a running game, a replay's load from
   the command line) left the user in different states, the same save and
   server clock: c2a2g's entry, mid-fall, was moved one 1/32 s frame along
   the velocity by the first and stopped by the second (2026-12-22). The
   tape keeps the state the recording began from; a replay puts the user
   there */
typedef struct
{
	float  at[3], vel[3];
	int    flags;  // FL_ONGROUND and FL_DUCKING: how the next move treats the user
	double time;   // the server's clock, compared (never set)
} begin_t;

#define BEGIN_FLAGS ( FL_ONGROUND | FL_DUCKING )

/* FNV-1a over the mark's values */
static uint32_t T_Hash( const mark_t *m )
{
	uint32_t    h = 2166136261u;
	const byte *b = (const byte *)m;
	size_t      i;

	for( i = 0; i < sizeof( *m ); i++ )
		h = ( h ^ b[i] ) * 16777619u;
	return h;
}

/* the world's state as one number: every live entity's place, motion,
   think time, solidity and health, so two runs' traces name the first
   frame where anything in the world parts, not only the player (K13, c1a2:
   the player parted where the recording stepped on a cockroach the replay
   had elsewhere) */
static uint32_t T_Fnv( uint32_t h, const void *p, size_t n )
{
	const byte *b = (const byte *)p;

	for( size_t i = 0; i < n; i++ )
		h = ( h ^ b[i] ) * 16777619u;
	return h;
}

static uint32_t T_EntHash( const edict_t *e )
{
	uint32_t h = 2166136261u;

	h = T_Fnv( h, e->v.origin, sizeof( e->v.origin ));
	h = T_Fnv( h, e->v.velocity, sizeof( e->v.velocity ));
	h = T_Fnv( h, e->v.angles, sizeof( e->v.angles ));
	h = T_Fnv( h, &e->v.nextthink, sizeof( e->v.nextthink ));
	h = T_Fnv( h, &e->v.solid, sizeof( e->v.solid ));
	h = T_Fnv( h, &e->v.movetype, sizeof( e->v.movetype ));
	h = T_Fnv( h, &e->v.health, sizeof( e->v.health ));
	return h;
}

static void T_World( void )
{
	uint32_t h = 2166136261u;
	int      n = 0;

	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];
		uint32_t      eh;

		if( e->free )
			continue;
		eh = T_EntHash( e );
		h = T_Fnv( h, &i, sizeof( i ));
		h = T_Fnv( h, &eh, sizeof( eh ));
		n++;
		if( tape.dump_at && tape.frame >= tape.dump_at )
			Con_Printf( "rp-tape-dump: %u %d %s %08x at %.9g %.9g %.9g think %.9g\n", tape.frame, i,
				SV_ClassName( e ), eh, e->v.origin[0], e->v.origin[1], e->v.origin[2], e->v.nextthink );
	}
	Con_Printf( "rp-tape-world: %u hash %08x of %d\n", tape.frame, h, n );
}

/* the frames a segment's save loads in: the numbers reseeded too, from
   the segment and the server's time, which a recording and its replay
   share there (a segment begins at the same server time in both). Before
   (K13, 2026-12-22), they went on from whatever the process had drawn: a
   fresh check's state, or the last map's in a whole run, so what thought
   while the save loaded drew differently. c1a2 found it: the world's hash
   parted at frame 1 in one env_spark's think time, and at frame 1473 the
   recording stepped on a cockroach the replay had wandered elsewhere */
/* every reseed through here: with -rptapetrace, the ones around a
   segment's start said (where, its state, the server's time, and the
   draws since the last), so two runs' logs name the first one that
   differs */
extern int rp_rand_draws;

static void T_Reseed( const char *where, uint32_t seed )
{
	if( tape.trace_n && ( tape.state != T_RUN || tape.frame < 3u ))
		Con_Printf( "rp-tape-seed: %s state %d seg %d frame %u time %.6f sim %d draws %d seed %08x\n", where,
			(int)tape.state, tape.seg, tape.frame, SV_Active( ) ? sv.time : -1.0, SV_Active( ) ? sv.simulating : -1,
			rp_rand_draws, seed );
	rp_rand_draws = 0;
	COM_SetRandomSeed( (int)seed );
}

static void T_LoadSeed( void )
{
	uint32_t t = SV_Active( ) ? (uint32_t)( sv.time * 1000.0 + 0.5 ) : 0u;

	T_Reseed( "load", 0x10ADu + (uint32_t)tape.seg * 7919u + t * 31u );
}

static void T_Seed( void )
{
	T_Reseed( "host", (uint32_t)( 0x5EED + tape.seg * 7919 + (int)tape.frame ));
}

/* a drift: said once; in a rescued replay (the X51v's: `-rpbot` given
   too) the bot finishes the map from where the player is, and the next
   map's tape takes over at its own start (docs/research/hl-taped-run.md,
   "A drift is repaired, not a failure") */
static void T_Drift( void )
{
	tape.drifted = 1;
	if( tape.mode == 2 && tape.rescue && !tape.bot )
	{
		tape.bot = 1;
		tape.bot_at = tape.frame;
		Con_Printf( "rp-tape: segment %d (%s): the bot finishes the map from frame %u\n", tape.seg, tape.map,
			tape.frame );
	}
}

/* a played tape's header read alone: 1 when segment `seg` was taped on
   `map` from within 64 units of `at` (the X51v's bot may finish a map by
   another way than the taping did, or go back a map: the numbers then no
   longer follow the game, and the tape of the map it is on is found) */
static int T_Fits( int seg, const char *map, const float *at )
{
	char    path[64];
	byte    h[4 + 32 + sizeof( begin_t )];
	begin_t b;
	file_t *f;
	int     ok;
	vec3_t  d;

	if( seg < 0 || seg > 999 )
		return 0;
	Q_snprintf( path, sizeof( path ), "tapes/%03d.rpt", seg );
	f = FS_Open( path, "rb", true );
	if( !f )
		return 0;
	ok = FS_Read( f, h, sizeof( h )) == (fs_offset_t)sizeof( h );
	FS_Close( f );
	if( !ok || memcmp( h, "RPT3", 4 ))
		return 0;
	h[4 + 31] = 0;
	if( Q_stricmp( (const char *)h + 4, map ))
		return 0;
	memcpy( &b, h + 4 + 32, sizeof( b ));
	VectorSubtract( b.at, at, d );
	return VectorLength( d ) <= 64.0f;
}

/* the server time segment `seg` was taped from, when it was taped on
   `map`; -1 otherwise */
static double T_TapedTime( int seg, const char *map )
{
	char    path[64];
	byte    h[4 + 32 + sizeof( begin_t )];
	begin_t b;
	file_t *f;
	int     ok;

	Q_snprintf( path, sizeof( path ), "tapes/%03d.rpt", seg );
	f = FS_Open( path, "rb", true );
	if( !f )
		return -1.0;
	ok = FS_Read( f, h, sizeof( h )) == (fs_offset_t)sizeof( h );
	FS_Close( f );
	h[4 + 31] = 0;
	if( !ok || memcmp( h, "RPT3", 4 ) || Q_stricmp( (const char *)h + 4, map ))
		return -1.0;
	memcpy( &b, h + 4 + 32, sizeof( b ));
	return b.time;
}

/* the tape for the map the game is on, when segment `tape.seg`'s is for
   another: the nearest number either way within 16 whose map and start
   fit (T_Fits), or tape.seg as it was */
static void T_Resync( void )
{
	edict_t *me = T_Player( );
	int      k;

	if( tape.mode != 2 || !tape.rescue || !me || T_Fits( tape.seg, sv.name, me->v.origin ))
		return;
	for( k = 1; k <= 16; k++ )
	{
		int seg = T_Fits( tape.seg + k, sv.name, me->v.origin ) ? tape.seg + k
			: T_Fits( tape.seg - k, sv.name, me->v.origin ) ? tape.seg - k : -1;

		if( seg >= 0 )
		{
			Con_Printf( "rp-tape: segment %d is taped for another map: %s's own, segment %d, takes over\n",
				tape.seg, sv.name, seg );
			tape.seg = seg;
			return;
		}
	}
}

static void T_Begin( void )
{
	char path[64];

	T_Resync( );
	Q_strncpy( tape.map, sv.name, sizeof( tape.map ));
	Q_snprintf( path, sizeof( path ), "tapes/%03d.rpt", tape.seg );
	tape.frame = 0;
	tape.len = tape.at = tape.eof = 0;
	tape.htype = -1;
	tape.drifted = 0;
	tape.bot = 0;
	tape.bot_at = 0;
	tape.syncs = tape.moves = tape.fixes = 0;
	memset( &tape.last, 0, sizeof( tape.last ));
	tape.f = FS_Open( path, tape.mode == 1 ? "wb" : "rb", tape.mode == 1 );
	if( !tape.f )
	{
		Con_Printf( "rp-tape: segment %d (%s): %s can't be opened\n", tape.seg, tape.map, path );
		if( tape.mode == 2 && tape.rescue )
		{
			tape.state = T_RUN;
			T_Drift( );
			return;
		}
		tape.state = T_DONE;
		if( tape.mode == 2 )
			Cbuf_AddText( "quit\n" );
		return;
	}
	if( tape.mode == 1 )
	{
		edict_t *me = T_Player( );
		begin_t  b;

		memset( &b, 0, sizeof( b ));
		if( me )
		{
			VectorCopy( me->v.origin, b.at );
			VectorCopy( me->v.velocity, b.vel );
			b.flags = me->v.flags & BEGIN_FLAGS;
		}
		b.time = sv.time;
		T_Put( "RPT3", 4 );
		T_Put( tape.map, sizeof( tape.map ));
		T_Put( &b, sizeof( b ));
	}
	else
	{
		char     magic[4], map[32];
		begin_t  b;
		byte    *bb = (byte *)&b;
		edict_t *me = T_Player( );
		int      i;

		for( i = 0; i < 4; i++ )
			magic[i] = (char)T_GetU8( );
		for( i = 0; i < 32; i++ )
			map[i] = (char)T_GetU8( );
		map[31] = 0;
		for( i = 0; i < (int)sizeof( b ); i++ )
			bb[i] = (byte)T_GetU8( );
		if( memcmp( magic, "RPT3", 4 ) || Q_stricmp( map, tape.map ))
		{
			Con_Printf( "rp-tape: segment %d: %s is taped for %s, the game is on %s\n", tape.seg, path,
				map, tape.map );
			tape.state = T_RUN;
			T_Drift( );
		}
		else if( me )
		{
			vec3_t d;

			VectorSubtract( b.at, me->v.origin, d );
			if( VectorLength( d ) > 0.0f || !VectorCompare( b.vel, me->v.velocity )
				|| ( me->v.flags & BEGIN_FLAGS ) != b.flags )
				Con_Printf( "rp-tape: segment %d put at its taped start: moved (%.2f %.2f %.2f), moving (%.2f %.2f %.2f) for (%.2f %.2f %.2f)\n",
					tape.seg, d[0], d[1], d[2], b.vel[0], b.vel[1], b.vel[2], me->v.velocity[0],
					me->v.velocity[1], me->v.velocity[2] );
			VectorCopy( b.at, me->v.origin );
			VectorCopy( b.vel, me->v.velocity );
			me->v.flags = ( me->v.flags & ~BEGIN_FLAGS ) | b.flags;
			SV_LinkEdict( me, false );
			if( b.time != sv.time )
				Con_Printf( "rp-tape: segment %d begins at server time %.4f, taped at %.4f\n", tape.seg, sv.time,
					b.time );
			/* the clock to the tape's own to the last bit, within a
			   millisecond: the X51v's held start reached 1.1000 by a
			   step summed another way, 2.7e-8 s off the PC's, at the
			   same place and speed, and its first mark failed on that
			   alone (K13's seventh X51v run, 2026-12-23) */
			if( fabs( b.time - sv.time ) < 0.001 )
				sv.time = b.time;
		}
	}
	tape.state = T_RUN;
	T_Seed( );
	Con_Printf( "rp-tape: segment %d (%s) %s\n", tape.seg, tape.map, tape.mode == 1 ? "taping" : "playing" );
	/* a played segment's start lists the engine's pools, each with its
	   change since the last segment's: the first X51v taped run ran out
	   of memory 17 maps in (c1a1f, 36,676 KiB in use), and the heap's own
	   lines say only its high water; a pool that grows at every load is
	   the leak, one that comes and goes is a map's own size. A console
	   command between frames: nothing the game computes */
	/* and the renderer's textures, each with its size (R1003: its pool
	   held 6.5 MiB at c0a0 and 9.8 MiB ten maps on: the names say which
	   maps' textures stay) */
	if( tape.mode == 2 )
		Cbuf_AddText( "memlist\ntexturelist\n" );
	{
		mark_t m;

		T_Mark( &m );
		Con_Printf( "rp-tape: segment %d begins at server time %.4f, at (%.2f %.2f %.2f), moving (%.2f %.2f %.2f)\n",
			tape.seg, m.time, m.at[0], m.at[1], m.at[2], m.vel[0], m.vel[1], m.vel[2] );
	}
}

static void T_End( void )
{
	if( tape.mode == 1 )
	{
		char next[32];

		Q_strncpy( next, sv.name, sizeof( next ));
		T_PutU8( 'E' );
		T_PutU32( tape.frame );
		T_Put( next, sizeof( next ));
		T_Flush( );
		Con_Printf( "rp-tape: segment %d (%s) taped: %u frames, on to %s\n", tape.seg, tape.map, tape.frame,
			sv.name );
	}
	else
	{
		uint32_t at = 0;
		char     next[32] = "";
		int      i;

		/* anything but the end left: the replay left the map early */
		if( tape.bot )
			;
		else if( T_Peek( ) != 'E' )
			tape.drifted = 1;
		else
		{
			at = T_Take( );
			for( i = 0; i < 32; i++ )
				next[i] = (char)T_GetU8( );
			next[31] = 0;
		}
		if( tape.bot )
			Con_Printf( "rp-tape: segment %d (%s) did not replay exactly: the bot finished it from frame %u, on to %s at frame %u\n",
				tape.seg, tape.map, tape.bot_at, sv.name, tape.frame );
		else if( !tape.drifted && at == tape.frame && !Q_stricmp( next, sv.name ) && tape.fixes )
			Con_Printf( "rp-tape: segment %d (%s) replayed to the tape: %u frames, %u sync marks, %u of them reconciled, on to %s\n",
				tape.seg, tape.map, tape.frame, tape.syncs, tape.fixes, sv.name );
		else if( !tape.drifted && at == tape.frame && !Q_stricmp( next, sv.name ))
			Con_Printf( "rp-tape: segment %d (%s) replayed exactly: %u frames, %u sync marks, on to %s\n",
				tape.seg, tape.map, tape.frame, tape.syncs, sv.name );
		else
			Con_Printf( "rp-tape: segment %d (%s) did not replay exactly: left at frame %u for %s, taped at %u for %s\n",
				tape.seg, tape.map, tape.frame, sv.name, at, next );
	}
	if( tape.f )
		FS_Close( tape.f );
	tape.f = NULL;
	tape.seg++;
	tape.state = T_IDLE;
	/* one segment alone, played or taped (`record only:N`): done at its
	   map's end */
	if( tape.only )
	{
		tape.state = T_DONE;
		Cbuf_AddText( "quit\n" );
	}
}

/* ---- the engine's calls ---- */

/* whether taping or playing (the first call reads the words) */
static int T_On( void )
{
	static int looked;

	if( !looked )
	{
		char v[16];

		looked = 1;
		tape.mode = Sys_CheckParm( "-rptape" ) ? 1 : Sys_CheckParm( "-rptapeplay" ) ? 2 : 0;
		if( !tape.mode )
			return 0;
		tape.only = Sys_CheckParm( "-rponly" ) ? 1 : 0;
		tape.rescue = tape.mode == 2 && Sys_CheckParm( "-rpbot" ) ? 1 : 0;
		if( Sys_GetParmFromCmdLine( "-rptapedrift", v ))
			tape.drift_at = (uint32_t)Q_atoi( v );
		if( Sys_GetParmFromCmdLine( "-rptapetrace", v ))
			tape.trace_n = (uint32_t)Q_atoi( v );
		if( Sys_GetParmFromCmdLine( "-rptapedump", v ))
			tape.dump_at = (uint32_t)Q_atoi( v );
		/* a run from segment N (taped on, played on or played alone)
		   starts from N's save as the command line loaded it: the
		   segment begins when the client is back, never from a save of
		   that save. Retape 5's c4a3, taped on from its save, began from
		   one made again after a load, a server tick on (time 1.1501);
		   the whole game's replay, from the save its level change made,
		   at 1.1000, and drifted at its first mark */
		if( Sys_GetParmFromCmdLine( "-rpfrom", v ))
		{
			tape.seg = bound( 0, Q_atoi( v ), 999 );
			tape.state = T_WAIT_BACK;
		}
		else
			tape.state = tape.only ? T_WAIT_BACK : T_IDLE;
		RP_ShotClockStartAt( TAPE_HZ );
		Cvar_Set( "fps_max", "0" );
		Cvar_Set( "host_framerate", "0" );
		Con_Printf( "rp-tape: %s at 1/%d s a frame, from segment %d%s\n", tape.mode == 1 ? "taping" : "playing",
			TAPE_HZ, tape.seg, tape.only ? " alone" : "" );
	}
	return tape.mode != 0;
}

/* Host_Frame, after the frame's time is decided: the exact step, the
   frame counted, the numbers reseeded */
void RP_TapeHost( double *frametime )
{
	if( !T_On( ))
		return;
	*frametime = TAPE_STEP;
	tape.cmds = 0;
	if( tape.state == T_RUN )
	{
		tape.frame++;
		T_Seed( );
	}
	else if( tape.state == T_WAIT_GONE || tape.state == T_WAIT_BACK )
		T_LoadSeed( );
}

/* Host_ServerFrame, before the moves are read: the server's numbers from
   the server's own count (K13, 2026-12-22). With the reseed only at the
   host frame's start, what the client drew before the server ran went
   into the world: c1a2's world hash parted at frame 49 in two env_beams'
   think times, c1a3's at frame 1 in a speaker's, each a random draw, the
   rest of the world equal. The client's reconnect after a load and its
   frame's work differ between a recording and a fresh replay; the
   server's frames don't */
void RP_TapeServer( void )
{
	if( !T_On( ))
		return;
	if( tape.state == T_RUN )
		T_Reseed( "server", 0x5E7Fu + (uint32_t)tape.seg * 7919u + tape.frame * 2654435761u );
	else if( tape.state == T_WAIT_GONE || tape.state == T_WAIT_BACK )
		T_LoadSeed( );
}

/* SV_SpawnServer, after the engine's own salts: the world spawned or
   restored, then its settle frames, from the segment's seed */
void RP_TapeSpawn( void )
{
	/* the segment's number alone: here a recording's old map may still
	   count as running and a fresh check's has none, so not the time */
	if( T_On( ))
		T_Reseed( "spawn", 0x5BA4u + (uint32_t)tape.seg * 7919u );
}

/* SV_RunCmd: the seed a move's weapons draw their spread from (the game's
   shared random, through CmdStart). The engine gives the netchan's
   sequence number, which no tape holds and which a load's reconnect
   counts by the wall clock (its handshake resends on real time): K13's
   retape, 2026-12-22, a second check of c1a3 the same as the first, both
   apart from the recording, where the bot fought from 2 s in. While taped
   or played: from the segment and the frame, the same everywhere */
/* the tape, not the bot, owns the game: a played segment the bot hasn't
   taken over, and every segment's save, load and reconnect between them
   (bot_rp.c's clock watch stands down: the first X51v taped runs' two
   loads a map took over 40 s, and the watch loaded the card's last
   autosave, an earlier run's c1a1, at c0a0b's start) */
int RP_TapeOwns( void )
{
	return T_On( ) && tape.mode == 2 && ( tape.state != T_RUN || !tape.bot );
}

int RP_TapeCmdSeed( int seed )
{
	if( !T_On( ))
		return seed;
	return (int)( 0x5EEDu + (uint32_t)tape.seg * 7919u + tape.frame * 31u + tape.cmds++ );
}

/* Platform_RunEvents, before the bot: the clock's step, the segment's
   start and end, the sync marks, the taped commands. Returns whether the
   bot may play this frame (not while a segment's save and load are on
   their way). */
int RP_TapeEvents( void )
{
	int active;

	if( !T_On( ))
		return 1;
	RP_ShotClockStep( );
	/* with the user in the game: K13's whole taping (2026-12-22) asked for a
	   segment's save in a map the user was falling out of again, "Can't
	   savegame without a client!", and ten segments began from nothing at
	   (0, 0, 0) */
	active = cls.state == ca_active && SV_Active( ) && sv.name[0] && T_Player( );
	switch( tape.state )
	{
	case T_IDLE:
		/* a played segment's save waits for the server's clock to reach the
		   time its tape began from: the first frame with the client back
		   comes after however many server frames the device's load took.
		   The X51v's came one frame before the PC's from c1a1 on (1.0500
		   against the taped 1.1000, the first falling step not yet run:
		   -24.80 against -49.60), and every such segment drifted at its
		   first mark (K13's fourth X51v run, 2026-12-22) */
		/* the load puts the game one server step on from its save (K13's
		   fifth X51v run, 2026-12-23: every save held to the taped time
		   began a step late, 1.1500 against 1.1000), so the save waits
		   until a step on reaches the taped start, the server's own step
		   (sv.frametime; a frame spent measuring it put the PC's save a
		   step late too) */
		if( active && tape.mode == 2 && !tape.only )
		{
			double want = T_TapedTime( tape.seg, sv.name );

			if( want > 0.0 && sv.time + sv.frametime + 0.0001 < want )
				return 0;
		}
		if( active )
		{
			if( tape.mode == 2 )
				Con_Printf( "rp-tape: segment %d's save at server time %.4f\n", tape.seg, sv.time );
			/* the old one gone first, so a save that didn't take is seen
			   as one (below), never loaded in its place */
			FS_Delete( va( "save/rpt-%03d.sav", tape.seg ));
			Q_strncpy( tape.saving, sv.name, sizeof( tape.saving ));
			Cbuf_AddText( va( "save rpt-%03d\nload rpt-%03d\n", tape.seg, tape.seg ));
			tape.state = T_WAIT_GONE;
		}
		return 0;
	case T_WAIT_GONE:
		if( cls.state != ca_active )
			tape.state = T_WAIT_BACK;
		return 0;
	case T_WAIT_BACK:
		if( !active )
			return 0;
		/* a segment begins only from its own save, on the map it was made
		   on: else the save is made again where the user is now. A save
		   loaded by the command line (a segment played alone) was asked
		   on no map here: its own map is the one it brought (the K13
		   check of 2026-12-22 made every segment's save again, 0.1 s
		   later, and all drifted at their first mark) */
		if( tape.saving[0] &&
			( Q_stricmp( sv.name, tape.saving ) || !FS_FileExists( va( "save/rpt-%03d.sav", tape.seg ), true )))
		{
			Con_Printf( "rp-tape: segment %d's save on %s didn't take (on %s now): made again\n", tape.seg,
				tape.saving, sv.name );
			tape.state = T_IDLE;
			return 0;
		}
		/* a played segment begins at the server time its tape began at: from
		   c1a1 on the X51v's client came back from the load one server
		   frame sooner than the PC's (1.0500 against 1.1000, the saves
		   both at 1.0500), at the same place and speed; each such
		   segment drifted at its first mark on the clock alone (K13's
		   sixth X51v run, 2026-12-23). The server runs on to the taped
		   time with no moves, and T_Begin puts the user at the taped
		   start */
		if( tape.mode == 2 )
		{
			double want = T_TapedTime( tape.seg, sv.name );

			if( want > 0.0 && sv.time + 0.0001 < want )
				return 0;
		}
		T_Begin( );
		return tape.state == T_RUN;
	case T_RUN:
		if( Q_stricmp( sv.name, tape.map ))
		{
			T_End( );
			return 0;
		}
		/* a tape with nothing left and no end record (a recording cut off
		   by its run's limit): said, and the replay stops there, never
		   idling out the run's hours */
		if( tape.mode == 2 && !tape.bot && tape.rescue && T_Peek( ) < 0 )
		{
			Con_Printf( "rp-tape: segment %d (%s): its tape ran out at frame %u, before the map's end\n", tape.seg,
				tape.map, tape.frame );
			T_Drift( );
		}
		else if( tape.mode == 2 && !tape.bot && T_Peek( ) < 0 )
		{
			Con_Printf( "rp-tape: segment %d (%s) did not replay exactly: its tape ran out at frame %u, before the map's end\n",
				tape.seg, tape.map, tape.frame );
			FS_Close( tape.f );
			tape.f = NULL;
			tape.state = T_DONE;
			Cbuf_AddText( "quit\n" );
			return 0;
		}
		break;
	default:
		return 0;
	}

	/* -rptapetrace N: the state each move starts from, the same line in a
	   recording and a replay, so the frame where the two first differ and
	   what differs is read off two logs (K13: c1a1a's check drifted at its
	   first mark, slowed by friction the recording didn't have) */
	if( tape.frame < tape.trace_n )
	{
		edict_t *me = T_Player( );

		T_World( );

		if( me )
			Con_Printf( "rp-tape-trace: %u at %.9g %.9g %.9g v %.9g %.9g %.9g bv %.9g %.9g %.9g fl %d ground %d "
				"fr %.9g max %.9g grav %.9g water %d move %d\n", tape.frame, me->v.origin[0], me->v.origin[1],
				me->v.origin[2], me->v.velocity[0], me->v.velocity[1], me->v.velocity[2], me->v.basevelocity[0],
				me->v.basevelocity[1], me->v.basevelocity[2], me->v.flags & ( FL_ONGROUND | FL_DUCKING | FL_ONTRAIN ),
				me->v.groundentity ? NUM_FOR_EDICT( me->v.groundentity ) : -1, me->v.friction, me->v.maxspeed,
				me->v.gravity, me->v.waterlevel, me->v.movetype );
		/* what it stands on, when not the world: a corpse or a crate the
		   recording had and the replay hasn't is named here (K13, c1a2:
		   the recording stood on entity 320 at frame 1473, the replay on
		   the floor) */
		if( me && me->v.groundentity && NUM_FOR_EDICT( me->v.groundentity ) > 0 )
		{
			const edict_t *g = me->v.groundentity;

			Con_Printf( "rp-tape-trace: %u on %d %s at %.9g %.9g %.9g box %.9g %.9g %.9g to %.9g %.9g %.9g solid %d "
				"move %d dead %d\n", tape.frame, NUM_FOR_EDICT( g ), SV_ClassName( g ), g->v.origin[0],
				g->v.origin[1], g->v.origin[2], g->v.absmin[0], g->v.absmin[1], g->v.absmin[2], g->v.absmax[0],
				g->v.absmax[1], g->v.absmax[2], g->v.solid, g->v.movetype, g->v.deadflag );
		}
	}
	if( tape.mode == 2 && tape.drift_at && tape.frame == tape.drift_at && !tape.drifted )
	{
		Con_Printf( "rp-tape: segment %d (%s): a drift made at frame %u (-rptapedrift)\n", tape.seg, tape.map,
			tape.frame );
		T_Drift( );
	}

	/* the bot's map: nothing more read from its tape */
	if( tape.bot )
		return 1;

	/* the sync mark */
	if( tape.frame % TAPE_SYNC == 0 )
	{
		mark_t   m;
		uint32_t h;

		T_Mark( &m );
		h = T_Hash( &m );
		if( tape.mode == 1 )
		{
			T_PutU8( 'S' );
			T_PutU32( tape.frame );
			T_PutU32( h );
			T_Put( &m, sizeof( m ));
		}
		else if( T_Peek( ) == 'S' )
		{
			uint32_t at, want;
			mark_t   w;
			byte    *wb = (byte *)&w;
			size_t   i;

			at = T_Take( );
			want = T_GetU32( );
			for( i = 0; i < sizeof( w ); i++ )
				wb[i] = (byte)T_GetU8( );
			tape.syncs++;
			/* near the tape (T_Near): put back on it, as a game's server
			   puts its client back on the server's state, and played on */
			if( at == tape.frame && want != h && !tape.drifted && !tape.bot && T_Near( &w, &m ))
			{
				edict_t *me = T_Player( );

				if( me )
				{
					if( tape.fixes < 3 )
						Con_Printf( "rp-tape: segment %d (%s) reconciled at frame %u: (%.3f %.3f %.3f) apart, moving (%.3f %.3f %.3f) apart, clock %.4f s\n",
							tape.seg, tape.map, tape.frame, w.at[0] - m.at[0], w.at[1] - m.at[1], w.at[2] - m.at[2],
							w.vel[0] - m.vel[0], w.vel[1] - m.vel[1], w.vel[2] - m.vel[2], w.time - m.time );
					VectorCopy( w.at, me->v.origin );
					VectorCopy( w.vel, me->v.velocity );
					SV_LinkEdict( me, false );
					sv.time = w.time;
					tape.fixes++;
					h = want;
				}
			}
			if(( at != tape.frame || want != h ) && !tape.drifted )
			{
				Con_Printf( "rp-tape: segment %d (%s) drifted at frame %u (mark of frame %u)\n",
					tape.seg, tape.map, tape.frame, at );
				Con_Printf( "rp-tape:   taped: time %.4f at (%.2f %.2f %.2f) moving (%.2f %.2f %.2f) health %.1f\n",
					w.time, w.at[0], w.at[1], w.at[2], w.vel[0], w.vel[1], w.vel[2], w.health );
				Con_Printf( "rp-tape:   now:   time %.4f at (%.2f %.2f %.2f) moving (%.2f %.2f %.2f) health %.1f\n",
					m.time, m.at[0], m.at[1], m.at[2], m.vel[0], m.vel[1], m.vel[2], m.health );
				/* the values that differ, to the bit: the X51v's replay of
				   a PC tape drifted at c0a0's frame 608 with every value
				   the same to two places (K13, 2026-12-22); how far apart
				   in units in the last place says rounding from a real
				   difference */
				{
					static const char *names[7] = { "x", "y", "z", "vx", "vy", "vz", "health" };
					const float        tw[7] = { w.at[0], w.at[1], w.at[2], w.vel[0], w.vel[1], w.vel[2], w.health };
					const float        tn[7] = { m.at[0], m.at[1], m.at[2], m.vel[0], m.vel[1], m.vel[2], m.health };
					char               line[320];
					size_t             o = 0;

					line[0] = 0;
					for( int k = 0; k < 7 && o < sizeof( line ) - 64; k++ )
					{
						int32_t bw, bn;

						memcpy( &bw, &tw[k], 4 );
						memcpy( &bn, &tn[k], 4 );
						if( bw != bn )
							o += Q_snprintf( line + o, sizeof( line ) - o, " %s %.9g/%.9g (%ld ulp)", names[k], tw[k],
								tn[k], (long)bn - (long)bw );
					}
					if( w.time != m.time && o < sizeof( line ) - 64 )
						o += Q_snprintf( line + o, sizeof( line ) - o, " time %.17g/%.17g", w.time, m.time );
					Con_Printf( "rp-tape:   apart (taped/now):%s\n", o ? line : " nothing (padding?)" );
				}
				T_Drift( );
			}
		}
	}
	/* the commands taped at this frame */
	if( tape.mode == 2 )
	{
		while( T_Peek( ) == 'C' )
		{
			uint32_t n, i;
			char     text[256];

			if( tape.hframe != tape.frame )
				break;
			T_Take( );
			n = T_GetU16( );
			for( i = 0; i < n; i++ )
			{
				byte c = (byte)T_GetU8( );

				if( i < sizeof( text ) - 2 )
					text[i] = (char)c;
			}
			text[Q_min( n, sizeof( text ) - 2 )] = 0;
			if( Sys_CheckParm( "-rptapelog" ))
				Con_Printf( "rp-tape: frame %u gives %s\n", tape.frame, text );
			Q_strncat( text, "\n", sizeof( text ));
			Cbuf_AddText( text );
		}
	}
	return tape.mode == 1;
}

/* the bot's commands (bot_rp.c): each line but the moves' own (+ and -,
   wait: those are in the moves) taped at its frame */
void RP_TapeNote( const char *text )
{
	const char *s = text;

	if( !T_On( ) || tape.mode != 1 || tape.state != T_RUN )
		return;
	while( *s )
	{
		const char *e = s;
		int        n;

		while( *e && *e != '\n' && *e != ';' )
			e++;
		n = (int)( e - s );
		if( n > 0 && *s != '+' && *s != '-' && Q_strncmp( s, "wait", 4 ) && n < 250 )
		{
			T_PutU8( 'C' );
			T_PutU32( tape.frame );
			T_PutU16( n );
			T_Put( s, n );
		}
		s = *e ? e + 1 : e;
	}
}

enum
{
	M_LERP = 1 << 0, M_MSEC = 1 << 1, M_PITCH = 1 << 2, M_YAW = 1 << 3, M_ROLL = 1 << 4, M_FWD = 1 << 5,
	M_SIDE = 1 << 6, M_UP = 1 << 7, M_LIGHT = 1 << 8, M_BUTTONS = 1 << 9, M_IMPULSE = 1 << 10, M_WEAPON = 1 << 11
};

/* CL_CreateCmd, the move made: taped, or replaced by the tape's */
#ifdef RP_NO_BOT // the game as shipped (in_rp.c)
static void RP_GhostMove( usercmd_t *cmd ) { }
#else
void RP_GhostMove( usercmd_t *cmd ); // bot_rp.c: the runner's own move (K13)
#endif

void RP_TapeMove( usercmd_t *cmd )
{
	usercmd_t *l = &tape.last;

	if( tape.mode != 2 )
		RP_GhostMove( cmd );

	/* from a segment's save asked to its first frame (the save, the load, the
	   reconnect): an empty move, recording and replay alike, so what the
	   load leaves is the save's alone. K13's check, 2026-12-22: the bot's
	   held keys (+forward, never taped: the moves carry them) kept moving
	   the user through the load frames of a recording and nobody's in a
	   replay, so the same save began 2.9 units and 92 u/s apart (c1a0d)
	   or with a slide the replay didn't have (c1a1a, apart at frame 32);
	   the begin record put back where and how fast, never the ground,
	   duck and step state the move had changed */
	if( T_On( ) && !tape.bot && ( tape.state == T_IDLE || tape.state == T_WAIT_GONE || tape.state == T_WAIT_BACK ))
	{
		cmd->forwardmove = cmd->sidemove = cmd->upmove = 0.0f;
		cmd->buttons = 0;
		cmd->impulse = 0;
		cmd->weaponselect = 0;
		return;
	}
	if( !T_On( ) || tape.state != T_RUN || tape.bot )
		return;
	if( tape.mode == 1 )
	{
		uint32_t m = 0;

		if( cmd->lerp_msec != l->lerp_msec ) m |= M_LERP;
		if( cmd->msec != l->msec ) m |= M_MSEC;
		if( cmd->viewangles[0] != l->viewangles[0] ) m |= M_PITCH;
		if( cmd->viewangles[1] != l->viewangles[1] ) m |= M_YAW;
		if( cmd->viewangles[2] != l->viewangles[2] ) m |= M_ROLL;
		if( cmd->forwardmove != l->forwardmove ) m |= M_FWD;
		if( cmd->sidemove != l->sidemove ) m |= M_SIDE;
		if( cmd->upmove != l->upmove ) m |= M_UP;
		if( cmd->lightlevel != l->lightlevel ) m |= M_LIGHT;
		if( cmd->buttons != l->buttons ) m |= M_BUTTONS;
		if( cmd->impulse != l->impulse ) m |= M_IMPULSE;
		if( cmd->weaponselect != l->weaponselect ) m |= M_WEAPON;
		T_PutU8( 'M' );
		T_PutU32( tape.frame );
		T_PutU16( m );
		if( m & M_LERP ) T_PutU16( (uint16_t)cmd->lerp_msec );
		if( m & M_MSEC ) T_PutU8( cmd->msec );
		if( m & M_PITCH ) T_PutF( cmd->viewangles[0] );
		if( m & M_YAW ) T_PutF( cmd->viewangles[1] );
		if( m & M_ROLL ) T_PutF( cmd->viewangles[2] );
		if( m & M_FWD ) T_PutF( cmd->forwardmove );
		if( m & M_SIDE ) T_PutF( cmd->sidemove );
		if( m & M_UP ) T_PutF( cmd->upmove );
		if( m & M_LIGHT ) T_PutU8( cmd->lightlevel );
		if( m & M_BUTTONS ) T_PutU16( cmd->buttons );
		if( m & M_IMPULSE ) T_PutU8( cmd->impulse );
		if( m & M_WEAPON ) T_PutU8( cmd->weaponselect );
		*l = *cmd;
		tape.moves++;
		return;
	}
	if( T_Peek( ) == 'M' )
	{
		uint32_t at, m;

		at = T_Take( );
		m = T_GetU16( );
		if( m & M_LERP ) l->lerp_msec = (int16_t)T_GetU16( );
		if( m & M_MSEC ) l->msec = (byte)T_GetU8( );
		if( m & M_PITCH ) l->viewangles[0] = T_GetF( );
		if( m & M_YAW ) l->viewangles[1] = T_GetF( );
		if( m & M_ROLL ) l->viewangles[2] = T_GetF( );
		if( m & M_FWD ) l->forwardmove = T_GetF( );
		if( m & M_SIDE ) l->sidemove = T_GetF( );
		if( m & M_UP ) l->upmove = T_GetF( );
		if( m & M_LIGHT ) l->lightlevel = (byte)T_GetU8( );
		if( m & M_BUTTONS ) l->buttons = (uint16_t)T_GetU16( );
		if( m & M_IMPULSE ) l->impulse = (byte)T_GetU8( );
		if( m & M_WEAPON ) l->weaponselect = (byte)T_GetU8( );
		if( at != tape.frame && !tape.drifted )
		{
			Con_Printf( "rp-tape: segment %d (%s): the move of frame %u came at frame %u\n", tape.seg,
				tape.map, at, tape.frame );
			T_Drift( );
		}
		cmd->lerp_msec = l->lerp_msec;
		cmd->msec = l->msec;
		VectorCopy( l->viewangles, cmd->viewangles );
		VectorCopy( l->viewangles, cl.viewangles );
		cmd->forwardmove = l->forwardmove;
		cmd->sidemove = l->sidemove;
		cmd->upmove = l->upmove;
		cmd->lightlevel = l->lightlevel;
		cmd->buttons = l->buttons;
		cmd->impulse = l->impulse;
		cmd->weaponselect = l->weaponselect;
		tape.moves++;
	}
	else
	{
		/* no move left for this frame: stand still (a drift, said once) */
		memset( cmd, 0, sizeof( *cmd ));
		if( !tape.drifted )
		{
			Con_Printf( "rp-tape: segment %d (%s): no move taped for frame %u\n", tape.seg, tape.map, tape.frame );
			T_Drift( );
		}
	}
}

/* whether a tape is playing (the bot stands aside) */
int RP_TapePlaying( void )
{
	return T_On( ) && tape.mode == 2;
}
