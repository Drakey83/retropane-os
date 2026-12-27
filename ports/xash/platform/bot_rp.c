/*
bot_rp.c - RetroPane OS (Dell Axim X51v): the campaign bot (R737)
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

/*
-rpbot: Gordon plays the campaign by themselves (2026-12-12;
docs/design/hl-campaign-test.md, ROADMAP 7h8).

Rule 0. The known Half-Life bots (HPB bot, jk_botti) play deathmatch on waypoint graphs and know nothing of
buttons, lifts or scripted scenes; tool-assisted runs replay a fixed input file on Valve's own binary. Ours
walks routes made from each map's own BSP (`cargo xtask hl-route`: the floors the player's hull fits, the
jumps, ladders and lifts, and the button and trigger chains that open the way), read from `rpbot.txt` in
the game's folder, and plays through the game's own input (the same console commands and view angles a
player's keys give), so the whole game runs as for a person: the server, the monsters' AI, physics and
scenes. Single-player runs the server in the same program, so the bot reads the truth from the server's own
records instead of guessing from what the client draws: who is a monster, alive and hostile (its flags,
dead flag and class), whether Gordon stands on something moving (a lift, a train: no "stuck" then), and
whether god mode is already on (the command is a toggle). Never stuck forever: no progress toward the next
point for 10 s of game time and the user is put there (`rp_setpos`), counted and logged, the target none;
fights hold that clock 30 s a route point at most (then the user walks on till the next point); a map that
holds the user 15 minutes of play, or a forced level change that leaves the user there 30 s, goes on to the
map its route leads to, counted and logged (the whole campaign's run 3 sat 50 minutes on c1a2 with the
clock held and no line). The clock is the fixed step's (-rpwalk's `host_framerate` and seed), so a play is
the same every time.

Its lines on stderr, each "rp-bot: ...": the maps entered, each exit
reached with its time, every fight and assist.
*/

#include "common.h"
#include "client.h"
#include "server.h"
#include <stdio.h>
#include <stdlib.h>
#include <stdarg.h>
#include <math.h>

/* K13: every command the bot gives is taped as well while a run is taped
   (tape_rp.c keeps those that aren't the moves' own), so a replay gives
   them at their frames: a put-on, god mode, a forced level change */
void RP_TapeNote( const char *text );
static void Bot_Cbuf( const char *text )
{
	RP_TapeNote( text );
	Cbuf_AddText( text );
}
#define Cbuf_AddText Bot_Cbuf

/* Each report line to the stderr the runner keeps (the run's report) and
   to the engine's console, which -log writes to engine.log flushed line
   by line: a run that never ends (the of 2026-12-14, 6 hours in c2a5d)
   is read while it plays, and a stop loses nothing (R782). The runner's
   C library has no getenv or file of the bot's own to open (ADR-0039
   rules 6 and 7), so the engine's own log is the live one. */
static void Bot_Say( const char *fmt, ... )
{
	char    line[512];
	va_list ap;

	va_start( ap, fmt );
	Q_vsnprintf( line, sizeof( line ), fmt, ap );
	va_end( ap );
	fprintf( stderr, "%s", line );
	Con_Printf( "%s", line );
}

/* a route point: where the feet go, and how */
/* ACT_SLIDE: a taught drop down slopes (the runner's fall cut short by each
   touch), followed as a drop with no free-fall gap check: on a slope the
   user gains speed across, so the fall's reach doesn't hold (c1a1c's
   shaft) */
enum { ACT_WALK, ACT_CROUCH, ACT_JUMP, ACT_DROP, ACT_CLIMB, ACT_SWIM, ACT_LIFT, ACT_DOOR, ACT_BREAK, ACT_SLIDE };
/* a leg's end */
enum { END_LEVEL, END_USE, END_TOUCH, END_WAIT };

#define BOT_POINTS 2048
#define BOT_LEGS   48

typedef struct
{
	float x, y, z;
	byte  act;
	byte  leg;   // which leg it belongs to
	byte  last;  // the leg's last point
	byte  low;   // only a ducked player fits here (Bot_Low)
} botpoint_t;

typedef struct
{
	byte  end;
	float aim[3];
} botleg_t;

static struct
{
	char        map[32], from[32], to[32];
	botpoint_t  *p;                // BOT_POINTS of them, taken only by a bot run
	botleg_t    leg[BOT_LEGS];
	int         n, legs, at;       // points, legs, the next point
	int         have;              // a route for this visit
	double      t0;                // the map's start (game time)
	double      last_t;            // the server's time last seen (it restarts each map)
	vec3_t      last_at;           // where the user stood then: a level change logs it
	double      best_t;            // when the best distance was last bettered
	float       best_d;            // the best distance to the next point
	int         started;           // the map's first commands sent
	int         ducking, forward, attacking;
	int         left, right;           // a side-step round what blocks the user held
	int         round_side;            // the side tried: -1 left, 1 right
	double      round_t;               // when that side was chosen
	int         blocked_said;          // the blocked line said for this stall
	int         enemy;             // edict number fought, or 0
	double      enemy_since;
	int         ignored[8], ignored_at;
	double      point_t;           // when the last route point was reached
	int         no_fights;         // fights held the route too long: none till the next point
	double      forced_t;          // when a level change was last forced (0: none)
	double      pressed_until;     // a use or jump being held
	double      walk_t;            // the place last said (the walk line)
	int         in_air;            // falling fast last frame (a landing rejoins ahead)
	double      land_wait_t;       // waiting since for a landing to come (a platform)
	double      use_t;             // stepping since toward a button out of reach
	double      end_wait_t;        // waiting since at a route's end for the map to change level
	double      drive_t;           // driving a train since (0: not)
	double      break_t;           // hitting a breakable in the way since (0: not)
	int         grab;              // the weapon the user is walking to pick up (0: none)
	double      grab_since, grab_look_t;
	int         grab_left[8], grab_left_at; // given up on (6 s each)
	int         grab_said;         // the last weapon whose pass was said
	unsigned    carry;             // the weapons bits on the last frame played (bit 31 the suit)
	double      chg_t;             // a level change forced through its trigger at (0: none)
	int         carry_said;        // this map's carry line said
	float       carry_hp, carry_ap;
	double      tap_t;             // the next control tap no sooner than
	float       drive_d;           // the nearest the user has driven to the point
	int         drive_try;         // stopped taps: forward, then use, in turn
	int         land_said;
	int         land_go;           // the point (+1) whose landing was judged coming: gone for, not judged again
	double      lift_t;            // a lift point reached: waiting on it since
	int         lift_moved;        // and the lift has carried the user
	double      lift_use_t;        // its use last pressed
	int         assists, maps;
	int         total_assists;
	int         untaken;           // forced level changes in a row that didn't take
	double      beat_t;            // the last heartbeat line (game time)
	int         loads;             // the map loaded again (a death or a trap's reload) this visit
	double      assist_t;          // when the last put-on was made (game time; 0: none to check)
	int         assist_from;       // the route point before it, to step back to
	int         stuck_at;          // the point whose put-on last ended in something solid
	int         stuck_n;           // how many times in a row it did
	int         same_at;           // the point the last assist was made at (-1: none this map)
	int         same_n;            // assists in a row made at it
	double      moved_t;           // when the bot last put the user somewhere itself (rp_setpos)
	int         short_route;       // the route reaches no exit ("reached false", or none)
	int         boss;              // the boss fought (edict number), or 0
	int         boss_group;        // the hit group it is hurt in
	int         boss_target;       // what is shot now: the boss or a crystal feeding it
	double      boss_t;            // when the fight began (0: none yet this map)
	double      boss_look_t;       // when a boss was last looked for
	double      boss_seen_t;       // when the target was last in the sight
	double      boss_ammo_t;       // when the ammo was last given
	double      boss_dead_t;       // when the boss died (0: alive or none)
	double      boss_say_t;        // the fight's last health line
} bot;

/* whether the player's hull at `at` starts in something solid */
static int Bot_Solid( edict_t *me, const vec3_t at )
{
	trace_t tr = SV_Move( at, me->v.mins, me->v.maxs, at, MOVE_NORMAL, me, false );
	return tr.startsolid || tr.allsolid;
}

/* The two hulls a player has (the engine's hull 1 standing, 3 ducked) and
   where each one's middle stands over a route point's feet: a point in
   a vent was tested, put on and raised as if the user stood there
   (K13's third whole run, c1a1c 2026-12-16: points 71-91 a vent, every
   one, the put-on at 81 raised 31 units clear, out of the vent and on
   top of it, 85 assists and the map's 15 minutes) */
static vec3_t bot_stand_min = { -16.0f, -16.0f, -36.0f }, bot_stand_max = { 16.0f, 16.0f, 36.0f };
static vec3_t bot_duck_min = { -16.0f, -16.0f, -18.0f }, bot_duck_max = { 16.0f, 16.0f, 18.0f };

static float Bot_Rise( const botpoint_t *p )
{
	return p->low ? 19.0f : 37.0f;
}

/* where the middle goes for point `p`, `lift` units over it */
static void Bot_Centre( const botpoint_t *p, float lift, vec3_t out )
{
	VectorSet( out, p->x, p->y, p->z + Bot_Rise( p ) + lift );
}

/* whether the hull point `p` needs (ducked or standing) starts in
   something solid at `at` (anything solid: the world, a door, a crate) */
static int Bot_SolidFor( edict_t *me, const botpoint_t *p, const vec3_t at )
{
	trace_t tr = SV_Move( at, p->low ? bot_duck_min : bot_stand_min, p->low ? bot_duck_max : bot_stand_max, at,
		MOVE_NORMAL, me, false );
	return tr.startsolid || tr.allsolid;
}

/* Whether only a ducked player fits at a route point: the standing hull
   meets the map's own world there and the ducked one doesn't. Read from
   the map itself, not the route's word for the move, so every route a
   vent passes through gets it: the generated one says crouch only for a
   plain walk (a breakable grate, a door or a drop in a vent is said as
   that), and a speedrun's points say how its runner moved. The world
   only: a door or a grate shut now is opened or broken by the time the
   user is there. Rule 0: a deathmatch bot's waypoints carry a crouch
   flag placed by hand or recorded from a player; ours asks the engine's
   own hulls at each point, so it needs neither. */
static int Bot_Low( const botpoint_t *p )
{
	vec3_t  up, down;
	trace_t ts, td;

	if( p->act == ACT_CROUCH )
		return 1;
	if( p->act == ACT_CLIMB || p->act == ACT_SWIM || p->act == ACT_LIFT )
		return 0;
	VectorSet( up, p->x, p->y, p->z + 37.0f );
	VectorSet( down, p->x, p->y, p->z + 19.0f );
	ts = SV_MoveNoEnts( up, bot_stand_min, bot_stand_max, up, MOVE_NOMONSTERS, NULL );
	if( !ts.startsolid && !ts.allsolid )
		return 0;
	td = SV_MoveNoEnts( down, bot_duck_min, bot_duck_max, down, MOVE_NOMONSTERS, NULL );
	return !td.startsolid && !td.allsolid;
}

static void Bot_Hold( const char *what, int *held, int want );

/* A put-on at point `p` (`at` its hull's middle): ducked first when the
   point is low, as the game's own movement leaves a player who ducked
   into a vent (FL_DUCKING, the ducked hull, the ducked eye; the engine's
   move keeps the user so while the standing hull doesn't fit), else the
   user would arrive standing in the vent's roof */
static void Bot_PutOn( edict_t *me, const botpoint_t *p, const vec3_t at )
{
	/* the duck goes in the command (rp_setpos's sixth word), so a taped
	   run holds it: written on the edict here, no replay did it (K13) */
	if( me && p->low )
		Bot_Hold( "duck", &bot.ducking, 1 );
	bot.moved_t = sv.time; // the move: not the map's teleport (Bot_Rejoin)
	Cbuf_AddText( va( "rp_setpos %.0f %.0f %.0f 0 %.0f %d\n", at[0], at[1], at[2], cl.viewangles[YAW],
		me && p->low ? 1 : 0 ));
}

/* The map moved the user (a trigger_teleport): the route rejoined at the
   point nearest where the user now stands, of points first..last-1, if one
   is within 160 units. Kept on the old point, the bot walked back for
   where the speedrunner stood before the teleport: c4a1's arrival sends
   the player from the landmark at (0 2496) to "tele" at (96 1936), the
   route's first two points are the landmark's, and walking back to them
   over Xen's void fell into "deathfall" (a player_loadsaved) three times,
   so the loop guard skipped the map (K13, 2026-12-22). Rule 0: a TAS's
   script plays the teleport frame by frame; the bot instead finds itself
   on the route again wherever the map puts the user, so any map's teleport
   works unscripted. */
static int Bot_Rejoin( const edict_t *me, int first, int last, const char *why )
{
	int   i, best = -1;
	float bd = 160.0f * 160.0f;

	for( i = first; i < last && i < bot.n; i++ )
	{
		float dx = bot.p[i].x - me->v.origin[0];
		float dy = bot.p[i].y - me->v.origin[1];
		float dz = bot.p[i].z - me->v.origin[2];
		float d = dx * dx + dy * dy + dz * dz;
		/* on the floor, as a point is reached (dz under 24, over -40 from the
		   feet): the nearest in 3D could be a floor up (K13 PC: c3a2,
		   fallen from 164 to 36, rejoined at point 33 108 over the feet,
		   walked into the wall under it and was put on) */
		float up = bot.p[i].z - ( me->v.origin[2] + me->v.mins[2] );

		if( up >= 24.0f || up <= -40.0f )
			continue;
		if( d < bd )
		{
			bd = d;
			best = i;
		}
	}
	if( best < 0 || best == bot.at )
		return 0;
	Bot_Say( "rp-bot: on %s %s: the route rejoined at point %d of %d (%.0f units from him), not %d\n",
		bot.map, why, best + 1, bot.n, sqrtf( bd ), bot.at + 1 );
	bot.at = best;
	bot.best_d = 1e9f;
	bot.best_t = sv.time;
	bot.point_t = sv.time;
	return 1;
}

static char bot_prev[32];

/* Each map entered from each map, counted over the run: a third entry by
   the same way is a loop (run 5 of the whole campaign bounced between
   c1a1c and c1a1d for an hour, each change resetting the map's 15-minute
   clock), and the bot goes on to its route's next map. */
#define BOT_WAYS 256
static struct
{
	char map[32], from[32];
	int  n;
} bot_ways[BOT_WAYS];

static int Bot_Way( const char *map, const char *from )
{
	int i;

	for( i = 0; i < BOT_WAYS && bot_ways[i].map[0]; i++ )
		if( !Q_stricmp( bot_ways[i].map, map ) && !Q_stricmp( bot_ways[i].from, from ))
			return ++bot_ways[i].n;
	if( i == BOT_WAYS )
		return 1;
	Q_strncpy( bot_ways[i].map, map, sizeof( bot_ways[i].map ));
	Q_strncpy( bot_ways[i].from, from, sizeof( bot_ways[i].from ));
	return bot_ways[i].n = 1;
}

static int Bot_Act( const char *w )
{
	static const char *names[] = { "walk", "crouch", "jump", "drop", "climb", "swim", "lift", "door", "break", "slide" };

	for( int i = 0; i < (int)ARRAYSIZE( names ); i++ )
		if( !Q_strcmp( w, names[i] ))
			return i;
	return ACT_WALK;
}

/* The route for this map entered from `from` (of the visits whose "from"
   matches, the one starting nearest `at`, where the user stands: two maps
   joined twice, as c2a5w and c2a5x are, have a visit for each way in
   (K13's taping, 2026-12-22: the one route worked from the other way in,
   1,400 units off, sent the user round c2a5w three times); else the map's
   first), parsed from rpbot.txt: lines

     map <map> from <from|(start)> to <next>
     reached <true|false>
     note ...
       <x> <y> <z> <act> [name]
       then <change level|use ...|touch ...> at <x> <y> <z>
*/
static void Bot_Load( const char *map, const char *from, const vec3_t at )
{
	fs_offset_t len = 0;
	byte        *file = FS_LoadFile( "rpbot.txt", &len, false );
	char        *s, *line;
	int         pick = -1, visit = -1, first = -1, near = -1, cand = 0;
	float       near_d = 0.0f;

	bot.n = bot.legs = bot.at = bot.land_go = 0;
	bot.end_wait_t = bot.drive_t = bot.chg_t = 0.0;
	bot.carry_said = 0;
	bot.grab = 0;
	memset( bot.grab_left, 0, sizeof( bot.grab_left ));
	bot.have = 0;
	bot.to[0] = 0;
	bot.short_route = 0;
	bot.boss = bot.boss_target = 0;
	bot.boss_t = bot.boss_look_t = bot.boss_seen_t = bot.boss_ammo_t = bot.boss_dead_t = bot.boss_say_t = 0.0;
	/* the points' room only in a bot run (32 KiB the kits' engine never
	   holds otherwise) */
	if( !bot.p )
		bot.p = calloc( BOT_POINTS, sizeof( *bot.p ));
	if( !bot.p )
	{
		if( file )
			Mem_Free( file );
		Bot_Say( "rp-bot: no memory for a route\n" );
		return;
	}
	if( !file )
	{
		Bot_Say( "rp-bot: no rpbot.txt in the game's folder (cargo xtask hl-route writes it)\n" );
		return;
	}
	/* two passes: which visit, then its points */
	for( int pass = 0; pass < 2; pass++ )
	{
		int in = 0;

		visit = -1;
		s = (char *)file;
		while( s < (char *)file + len && *s )
		{
			char  buf[160];
			int   k = 0;

			line = s;
			while( s < (char *)file + len && *s && *s != '\n' )
				s++;
			k = (int)Q_min( (size_t)( s - line ), sizeof( buf ) - 1 );
			memcpy( buf, line, k );
			buf[k] = 0;
			if( k && buf[k - 1] == '\r' )
				buf[k - 1] = 0;
			if( *s == '\n' )
				s++;

			if( !Q_strncmp( buf, "map ", 4 ))
			{
				char m[32] = "", f[32] = "", t[32] = "";

				visit++;
				sscanf( buf, "map %31s from %31s to %31s", m, f, t );
				in = !Q_stricmp( m, map );
				cand = 0;
				if( pass == 0 && in )
				{
					if( first < 0 )
						first = visit;
					if( !Q_stricmp( f, from ))
					{
						cand = 1;
						if( pick < 0 )
							pick = visit;
					}
				}
				if( pass == 1 )
				{
					in = in && visit == pick;
					if( in )
						Q_strncpy( bot.to, t, sizeof( bot.to ));
				}
				continue;
			}
			/* a way-in's visit: how far its first point is from the user */
			if( pass == 0 && cand && buf[0] == ' ' && buf[1] == ' ' && buf[2] != 't' )
			{
				vec3_t p;

				cand = 0;
				if( sscanf( buf, "%f %f %f", &p[0], &p[1], &p[2] ) == 3 )
				{
					float d = (float)VectorDistance( p, at );

					if( near < 0 || d < near_d )
					{
						near = visit;
						near_d = d;
					}
				}
			}
			if( pass == 0 || !in )
				continue;
			if( !Q_strncmp( buf, "reached false", 13 ))
				bot.short_route = 1;
			else if( !Q_strncmp( buf, "  then ", 7 ))
			{
				botleg_t *l;
				char     *at = Q_strstr( buf, " at " );

				if( bot.legs >= BOT_LEGS )
					continue;
				l = &bot.leg[bot.legs];
				l->end = !Q_strncmp( buf + 7, "use ", 4 ) ? END_USE
					: !Q_strncmp( buf + 7, "touch ", 6 ) ? END_TOUCH
					: !Q_strncmp( buf + 7, "wait ", 5 ) ? END_WAIT : END_LEVEL;
				l->aim[0] = l->aim[1] = l->aim[2] = 0.0f;
				if( at )
					sscanf( at + 4, "%f %f %f", &l->aim[0], &l->aim[1], &l->aim[2] );
				if( bot.n )
					bot.p[bot.n - 1].last = 1;
				bot.legs++;
			}
			else if( buf[0] == ' ' && buf[1] == ' ' && bot.n < BOT_POINTS )
			{
				botpoint_t *p = &bot.p[bot.n];
				char       act[16] = "";

				if( sscanf( buf, "%f %f %f %15s", &p->x, &p->y, &p->z, act ) == 4 )
				{
					p->act = (byte)Bot_Act( act );
					p->leg = (byte)bot.legs;
					p->last = 0;
					bot.n++;
				}
			}
		}
		if( pass == 0 )
		{
			if( near >= 0 )
				pick = near;
			if( pick < 0 )
				pick = first;
			if( pick < 0 )
				break;
		}
	}
	Mem_Free( file );
	bot.have = bot.n > 0;
	{
		int k, lows = 0;

		for( k = 0; k < bot.n; k++ )
			lows += bot.p[k].low = (byte)Bot_Low( &bot.p[k] );
		/* a jump up into a low place: low too (2), its landing point within 48
		   being low, so everything asking where the user fits there asks
		   the ducked hull: the solid test, the put-on, the crouch jump.
		   One rule for all of them: c1a4's point 8, a jump into a
		   crouch-only gap, was tested with the standing hull, "inside
		   something solid", put back three times (K13 PC). The walk up to
		   it stays standing (2 is not 1 there). */
		for( k = 0; k + 1 < bot.n; k++ )
		{
			const botpoint_t *q = &bot.p[k + 1];
			float qx = q->x - bot.p[k].x, qy = q->y - bot.p[k].y, qz = q->z - bot.p[k].z;

			if( bot.p[k].act == ACT_JUMP && !bot.p[k].low && q->low == 1
				&& qx * qx + qy * qy + qz * qz < 48.0f * 48.0f )
				bot.p[k].low = 2;
		}
		Bot_Say( "rp-bot: %s entered from %s: %s (%d points, %d legs, %d low)\n", map, from,
			bot.have ? "its route" : "no route", bot.n, bot.legs, lows );
	}
}

static edict_t *Bot_Player( void )
{
	if( !svs.clients || !svs.clients[0].edict || svs.clients[0].state != cs_spawned )
		return NULL;
	return svs.clients[0].edict;
}

/* A player's way round what blocks the user, before any put-on (K13: the
   taped run's recording was put on 602 times in 87 maps, 317 of them
   64-255 units: walking straight at the next point into a crate, a door's
   frame, a scientist or a step too tall, for 10 s). Rule 0: Valve's own
   bots (NextBot's stuck monitor) and every waypoint bot since PODBot do
   the same ladder; ours reads the truth from the server's own hull traces
   rather than guessing from what was drawn. After 1 s with no progress,
   on the ground: the player's hull traced 24 units on toward the point;
   blocked there but clear 40 units up (a step, a crate's top, a low
   rail): jump; blocked both ways: side-step, the side whose 45-degree way
   is clearer first, the other after 1.5 s more, alternating. The put-on
   after 10 s stays, the last resort, and counts against the run. */
static void Bot_Hold( const char *what, int *held, int want );

/* the side-step let go wherever the walk is (a fight, a wait, no route) */
static void Bot_RoundOff( void )
{
	Bot_Hold( "moveleft", &bot.left, 0 );
	Bot_Hold( "moveright", &bot.right, 0 );
	bot.round_side = 0;
	bot.blocked_said = 0;
	if( bot.break_t )
		Bot_Hold( "attack", &bot.attacking, 0 );
	bot.break_t = 0.0;
}

static int Bot_Clear( edict_t *me, const vec3_t from, float yaw_off, const vec3_t dir, float up, float len )
{
	vec3_t  a0, a1;
	trace_t tr;
	float   c = cosf( yaw_off ), s = sinf( yaw_off );
	float   dx = dir[0] * c - dir[1] * s, dy = dir[0] * s + dir[1] * c;

	VectorCopy( from, a0 );
	a0[2] += up;
	a1[0] = a0[0] + dx * len;
	a1[1] = a0[1] + dy * len;
	a1[2] = a0[2];
	tr = SV_Move( a0, me->v.mins, me->v.maxs, a1, MOVE_NORMAL, me, false );
	return tr.startsolid ? 0 : (int)( tr.fraction * 100.0f );
}

static void Bot_Face( const vec3_t eye, const vec3_t to, int pitch );

/* Blocked by something breakable (a crate, a pane, a grate the speedrunner
   smashed on the way): the user aims at its middle and hits it, a tap
   each 0.3 s, until it breaks: from a second stalled to the put-on's 10,
   the stall clock untouched, so a thing that won't break still ends in
   the put-on. Only what takes damage and isn't "only by trigger"
   (spawnflag 1). The route maker's "break" marks only grates it planned
   (K13 PC: c3a2's and c3a2e's taught routes walked into crates, rounded
   and put on) */
static int Bot_BreakAhead( edict_t *me, const vec3_t dir, double now )
{
	vec3_t   a, b, mid, eye;
	trace_t  tr;
	edict_t *e;

	VectorCopy( me->v.origin, a );
	VectorMA( a, 24.0f, dir, b );
	tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NORMAL, me, false );
	e = tr.ent;
	if( !e || e->free || e == svgame.edicts || e->v.takedamage == DAMAGE_NO || e->v.health <= 0.0f
		|| ( e->v.spawnflags & 1 ) || Q_strcmp( SV_ClassName( e ), "func_breakable" ))
	{
		if( bot.break_t )
			Bot_Hold( "attack", &bot.attacking, 0 );
		bot.break_t = 0.0;
		return 0;
	}
	if( !bot.break_t )
	{
		bot.break_t = now;
		bot.blocked_said = 3;
		Bot_Say( "rp-bot: on %s %s in the way before point %d: breaking it\n", bot.map,
			SV_ClassName( e ), bot.at + 1 );
	}
	/* aimed at the part of it nearest the eye along the way, not its
	   middle: a vent's grate is a long brush whose middle is out of a
	   crowbar's 32-unit reach (c1a2's vents: 9 s of swings, whole, then
	   the put-on, K13 PC) */
	VectorAdd( me->v.origin, me->v.view_ofs, eye );
	for( int i = 0; i < 3; i++ )
		mid[i] = Q_min( Q_max( eye[i] + dir[i] * 40.0f, e->v.absmin[i] + 1.0f ), e->v.absmax[i] - 1.0f );
	Bot_Face( eye, mid, 1 );
	if( now - bot.break_t > 3.0 && bot.blocked_said == 3 )
	{
		bot.blocked_said = 4;
		Bot_Say( "rp-bot: on %s the %s still whole after 3 s (health %.0f), holding %s\n", bot.map,
			SV_ClassName( e ), e->v.health, SV_GetString( me->v.weaponmodel )[0] ? SV_GetString( me->v.weaponmodel ) : "nothing" );
	}
	/* held as the fights hold it, let go a quarter of each half second
	   (a one-frame press each 0.3 s: health unchanged after 3 s, with the
	   crowbar and with the pistol, c1a1's and c1a2's grates, K13 PC pc13) */
	Bot_Hold( "attack", &bot.attacking, ((int)( now * 8.0 ) & 3 ) != 3 );
	return 1;
}

/* A weapon on the floor near the way (lying: a trigger, drawn; one carried
   is neither), as a player picks up what the user passes and a
   deathmatch bot detours for items: within 192 across, on the floor (24
   up to 40 down), a clear walk to it with floor halfway. Looked for each
   0.25 s; 6 s at most each, then left. A route passing 56 units from
   c1a1's crowbar never touched it, and c1a2's vent grates took the
   swings with nothing in the hands (K13 PC: put on in the vents, the
   grates "breaking" and whole) */
static const char *bot_grab_why;

static int Bot_GrabOk( edict_t *me, const vec3_t feet, const edict_t *w )
{
	vec3_t  a, b, mid;
	trace_t tr;
	float   dx = w->v.origin[0] - feet[0], dy = w->v.origin[1] - feet[1];
	float   up = w->v.origin[2] - feet[2];

	bot_grab_why = NULL;
	if( w->free || Q_strncmp( SV_ClassName( w ), "weapon_", 7 ) || dx * dx + dy * dy > 300.0f * 300.0f )
		return 0;
	bot_grab_why = "not lying (carried or hidden)";
	if( w->v.solid != SOLID_TRIGGER || ( w->v.effects & EF_NODRAW ))
		return 0;
	bot_grab_why = "over 192 across";
	if( dx * dx + dy * dy > 192.0f * 192.0f )
		return 0;
	bot_grab_why = "not on his floor";
	if( up > 24.0f || up < -40.0f )
		return 0;
	VectorCopy( me->v.origin, a );
	VectorSet( b, w->v.origin[0], w->v.origin[1], me->v.origin[2] + Q_max( up, 0.0f ));
	tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
	bot_grab_why = "no clear walk to it";
	if( tr.startsolid || ( tr.fraction < 1.0f && tr.ent != w ))
		return 0;
	VectorAverage( a, b, mid );
	VectorCopy( mid, b );
	b[2] -= 36.0f + 64.0f;
	tr = SV_Move( mid, vec3_origin, vec3_origin, b, MOVE_NOMONSTERS, me, false );
	bot_grab_why = "no floor on the way";
	if( tr.fraction >= 1.0f )
		return 0;
	bot_grab_why = NULL;
	return 1;
}

static int Bot_Grab( edict_t *me, const vec3_t feet, const vec3_t eye, double now )
{
	edict_t *w;

	if( bot.grab && ( now - bot.grab_since > 6.0 || !Bot_GrabOk( me, feet, &svgame.edicts[bot.grab] )))
	{
		if( now - bot.grab_since > 6.0 )
			bot.grab_left[bot.grab_left_at++ % ARRAYSIZE( bot.grab_left )] = bot.grab;
		bot.grab = 0;
		Bot_RoundOff( );
		bot.best_t = now;
	}
	if( !bot.grab && now >= bot.grab_look_t )
	{
		float bd = 1e9f;

		bot.grab_look_t = now + 0.25;
		for( int i = 1; i < svgame.numEntities; i++ )
		{
			edict_t *c = &svgame.edicts[i];
			float    dd;
			int      k, left = 0;

			for( k = 0; k < (int)ARRAYSIZE( bot.grab_left ); k++ )
				left |= bot.grab_left[k] == i;
			if( left )
				continue;
			if( !Bot_GrabOk( me, feet, c ))
			{
				/* why a weapon near the user is passed, once each (the
				   next fix is chosen by it) */
				if( bot_grab_why && bot.grab_said != i && Q_strcmp( bot_grab_why, "over 192 across" )
					&& Q_strcmp( bot_grab_why, "not lying (carried or hidden)" ))
				{
					bot.grab_said = i;
					Bot_Say( "rp-bot: on %s the %s %.0f units off passed: %s\n", bot.map, SV_ClassName( c ),
						VectorDistance( c->v.origin, me->v.origin ), bot_grab_why );
				}
				continue;
			}
			dd = VectorDistance2( c->v.origin, me->v.origin );
			if( dd < bd )
			{
				bd = dd;
				bot.grab = i;
			}
		}
		if( bot.grab )
		{
			bot.grab_since = now;
			Bot_Say( "rp-bot: on %s picking up the %s by point %d\n", bot.map,
				SV_ClassName( &svgame.edicts[bot.grab] ), bot.at + 1 );
		}
	}
	if( !bot.grab )
		return 0;
	w = &svgame.edicts[bot.grab];
	Bot_Face( eye, w->v.origin, 0 );
	Bot_Hold( "duck", &bot.ducking, 0 );
	Bot_Hold( "forward", &bot.forward, 1 );
	bot.best_t = now;
	return 1;
}

static void Bot_Round( edict_t *me, const vec3_t feet, const vec3_t to, float dxy, int riding, const botpoint_t *p, double now )
{
	int    want_l = 0, want_r = 0;
	double stalled = now - bot.best_t;

	if( stalled > 1.0 && !riding && dxy > 8.0f && ( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2
		&& p->act != ACT_CLIMB && p->act != ACT_SWIM && p->act != ACT_LIFT )
	{
		vec3_t dir;

		dir[0] = ( to[0] - feet[0] ) / dxy;
		dir[1] = ( to[1] - feet[1] ) / dxy;
		dir[2] = 0.0f;
		if( Bot_Clear( me, me->v.origin, 0.0f, dir, 0.0f, 24.0f ) < 100 )
		{
			if( Bot_Clear( me, me->v.origin, 0.0f, dir, 40.0f, 24.0f ) >= 100 )
			{
				if( now >= bot.pressed_until )
				{
					bot.pressed_until = now + 0.6;
					Cbuf_AddText( "+jump\nwait\n-jump\n" );
					if( bot.blocked_said != 1 )
						Bot_Say( "rp-bot: on %s blocked before point %d: jumped it\n", bot.map, bot.at + 1 );
					bot.blocked_said = 1;
				}
			}
			else if( Bot_BreakAhead( me, dir, now ))
				;
			else
			{
				if( !bot.round_side )
				{
					int l = Bot_Clear( me, me->v.origin, (float)M_PI_F / 4.0f, dir, 0.0f, 64.0f );
					int r = Bot_Clear( me, me->v.origin, -(float)M_PI_F / 4.0f, dir, 0.0f, 64.0f );

					bot.round_side = l >= r ? -1 : 1;
					bot.round_t = now;
				}
				else if( now - bot.round_t > 1.5 )
				{
					bot.round_side = -bot.round_side;
					bot.round_t = now;
				}
				if( bot.blocked_said != 2 )
				{
					/* what holds the user, said once: the next fix is chosen by it */
					vec3_t  b0, b1;
					trace_t th;

					VectorCopy( me->v.origin, b0 );
					VectorMA( b0, 24.0f, dir, b1 );
					th = SV_Move( b0, me->v.mins, me->v.maxs, b1, MOVE_NORMAL, me, false );
					Bot_Say( "rp-bot: on %s blocked before point %d by %s %s: round it to the %s\n", bot.map, bot.at + 1,
						th.ent ? SV_GetString( th.ent->v.classname ) : "the world",
						th.ent ? SV_GetString( th.ent->v.targetname ) : "",
						bot.round_side < 0 ? "left" : "right" );
				}
				bot.blocked_said = 2;
				want_l = bot.round_side < 0;
				want_r = bot.round_side > 0;
			}
		}
	}
	else if( stalled <= 1.0 )
	{
		bot.round_side = 0;
		bot.blocked_said = 0;
		if( bot.break_t )
			Bot_Hold( "attack", &bot.attacking, 0 );
		bot.break_t = 0.0;
	}
	Bot_Hold( "moveleft", &bot.left, want_l );
	Bot_Hold( "moveright", &bot.right, want_r );
}

/* Why a level change the user stands at didn't fire (K13: about 30 of the
   recording's maps were left by a forced change at the route's last
   point): the nearest trigger_changelevel, whether it is live (a solid
   trigger) or off till something turns it on, and whether the box
   overlaps it, said once per forced change */
static void Bot_WhyNoChange( void )
{
	const edict_t *me = Bot_Player( );
	const edict_t *best = NULL;
	float         best_d = 1e9f;
	int           i;

	if( !me )
		return;
	for( i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];
		vec3_t        c;
		float         d;

		if( e->free || Q_strcmp( SV_GetString( e->v.classname ), "trigger_changelevel" ))
			continue;
		VectorAverage( e->v.absmin, e->v.absmax, c );
		d = VectorDistance( c, me->v.origin );
		if( d < best_d )
		{
			best_d = d;
			best = e;
		}
	}
	if( !best )
	{
		Bot_Say( "rp-bot: on %s no trigger_changelevel at all\n", bot.map );
		return;
	}
	Bot_Say( "rp-bot: on %s the nearest level change is %.0f away, solid %d (%s), box (%.0f %.0f %.0f)-(%.0f %.0f %.0f), his (%.0f %.0f %.0f)-(%.0f %.0f %.0f): %s\n",
		bot.map, best_d, best->v.solid, best->v.solid == SOLID_TRIGGER ? "live" : "off",
		best->v.absmin[0], best->v.absmin[1], best->v.absmin[2], best->v.absmax[0], best->v.absmax[1], best->v.absmax[2],
		me->v.absmin[0], me->v.absmin[1], me->v.absmin[2], me->v.absmax[0], me->v.absmax[1], me->v.absmax[2],
		( me->v.absmin[0] <= best->v.absmax[0] && me->v.absmax[0] >= best->v.absmin[0]
		&& me->v.absmin[1] <= best->v.absmax[1] && me->v.absmax[1] >= best->v.absmin[1]
		&& me->v.absmin[2] <= best->v.absmax[2] && me->v.absmax[2] >= best->v.absmin[2] ) ? "inside it" : "not inside it" );
}

/* A forced level change made as the game makes one: the user is put
   standing inside the live trigger_changelevel nearest the route's last
   point (rp_setpos, taped like every put-on), so the game's own
   transition runs, with its landmark and everything the user carries.
   The console's "changelevel" loads the next map new: the suit the user
   had taken and every weapon were gone (K13 PC: "suit yes" into c1a0a,
   "suit no" out of it, its change forced). 3 s on the same map after (a
   use-only trigger, one switched off, no floor in it) and the console's
   change, as before. */
static void Bot_Key( const char *b, const char *e, const char *key, char *out, size_t size );

/* whether the trigger_changelevel with brush `model` ("*N") leads to
   `to`, read from the map's own entity text (the trigger's edict doesn't
   say where it goes), and its landmark into `lm` */
static int Bot_LeadsTo( const char *model, const char *to, char *lm, size_t lsize )
{
	const char *s = sv.worldmodel ? sv.worldmodel->entities : NULL;

	lm[0] = 0;
	while( model[0] && s && ( s = Q_strstr( s, "{" )))
	{
		const char *e = Q_strstr( s, "}" );
		char       cls[64], map[32], mod[16];

		if( !e )
			break;
		Bot_Key( s, e, "classname", cls, sizeof( cls ));
		Bot_Key( s, e, "map", map, sizeof( map ));
		Bot_Key( s, e, "model", mod, sizeof( mod ));
		if( !Q_stricmp( cls, "trigger_changelevel" ) && !Q_stricmp( map, to ) && !Q_strcmp( mod, model ))
		{
			Bot_Key( s, e, "landmark", lm, lsize );
			return 1;
		}
		s = e + 1;
	}
	return 0;
}

/* the box of the trigger_transition named `lm` (a level change's
   landmark: HL changes level only with the player inside it), from the
   map's text and its brush; 0 if the map has none */
static int Bot_TransitionBox( const char *lm, vec3_t mn, vec3_t mx )
{
	const char *s = sv.worldmodel ? sv.worldmodel->entities : NULL;

	while( lm[0] && s && ( s = Q_strstr( s, "{" )))
	{
		const char *e = Q_strstr( s, "}" );
		char       cls[64], name[64], model[16];
		int        n;

		if( !e )
			break;
		Bot_Key( s, e, "classname", cls, sizeof( cls ));
		Bot_Key( s, e, "targetname", name, sizeof( name ));
		Bot_Key( s, e, "model", model, sizeof( model ));
		n = model[0] == '*' ? Q_atoi( model + 1 ) : -1;
		if( !Q_stricmp( cls, "trigger_transition" ) && !Q_stricmp( name, lm ) && n > 0 && n < sv.worldmodel->numsubmodels )
		{
			VectorCopy( sv.worldmodel->submodels[n].mins, mn );
			VectorCopy( sv.worldmodel->submodels[n].maxs, mx );
			return 1;
		}
		s = e + 1;
	}
	return 0;
}

/* a place the standing hull fits, on a floor, overlapping the box
   [mn, mx]: its middle, else 14 to either side across its thin way (a
   trigger is often a 4-unit sheet in a doorway, its middle in the frame:
   c1a1's to c1a1a, K13 PC) */
static int Bot_StandIn( const vec3_t mn, const vec3_t mx, vec3_t out, int *ducked )
{
	static const float off[5][2] = { { 0, 0 }, { 14, 0 }, { -14, 0 }, { 0, 14 }, { 0, -14 } };
	vec3_t c, from, down;
	trace_t tr;

	VectorAverage( mn, mx, c );
	*ducked = 0;
	/* from its bottom, its middle and its top: a tall trigger's middle
	   can be in the wall over the door it fills (c1a4b's to c1a4f, 318
	   high, its door the lowest 110, K13 PC) */
	for( int k = 0; k < 20; k++ )
	{
		float hz = k < 5 ? mn[2] + 37.0f : k < 10 ? mn[2] + 55.0f : k < 15 ? c[2] : mx[2] - 37.0f;

		VectorSet( from, c[0] + off[k % 5][0], c[1] + off[k % 5][1], Q_max( hz, mn[2] + 37.0f ));
		VectorCopy( from, down );
		down[2] = mn[2] - 72.0f;
		tr = SV_MoveNoEnts( from, bot_stand_min, bot_stand_max, down, MOVE_NOMONSTERS, NULL );
		if( !tr.startsolid && !tr.allsolid && tr.fraction < 1.0f
			&& tr.endpos[2] + bot_stand_min[2] <= mx[2] && tr.endpos[2] + bot_stand_max[2] >= mn[2]
			&& tr.endpos[0] - 16.0f <= mx[0] && tr.endpos[0] + 16.0f >= mn[0]
			&& tr.endpos[1] - 16.0f <= mx[1] && tr.endpos[1] + 16.0f >= mn[1] )
		{
			VectorCopy( tr.endpos, out );
			return 1;
		}
	}
	/* ducked, on a floor in it (c1a2b's change to c1a2c is in a vent,
	   44 high: the standing hull never fits, K13 PC) */
	for( int k = 0; k < 10; k++ )
	{
		float hz = k < 5 ? mn[2] + 19.0f : c[2];

		VectorSet( from, c[0] + off[k % 5][0], c[1] + off[k % 5][1], Q_max( hz, mn[2] + 19.0f ));
		VectorCopy( from, down );
		down[2] = mn[2] - 54.0f;
		tr = SV_MoveNoEnts( from, bot_duck_min, bot_duck_max, down, MOVE_NOMONSTERS, NULL );
		if( !tr.startsolid && !tr.allsolid && tr.fraction < 1.0f
			&& tr.endpos[2] + bot_duck_min[2] <= mx[2] && tr.endpos[2] + bot_duck_max[2] >= mn[2] )
		{
			VectorCopy( tr.endpos, out );
			*ducked = 1;
			return 1;
		}
	}
	/* a sheet across a shaft with nothing under it (c1a3b's to c1a3c, 16
	   high): in it, falling through it touches it */
	for( int k = 0; k < 5; k++ )
	{
		VectorSet( from, c[0] + off[k][0], c[1] + off[k][1], c[2] );
		tr = SV_MoveNoEnts( from, bot_stand_min, bot_stand_max, from, MOVE_NOMONSTERS, NULL );
		if( !tr.startsolid && !tr.allsolid )
		{
			VectorCopy( from, out );
			return 1;
		}
	}
	return 0;
}

static void Bot_ForceChange( void )
{
	const edict_t *me = Bot_Player( );
	const edict_t *best = NULL;
	float         best_d = 1e9f;
	vec3_t        last, c;
	char          model[16], lm[64];
	vec3_t        at, vmn, vmx;

	bot.chg_t = sv.time;
	/* the one that leads to the route's next map, from the map's own
	   text (c1a0e's route ended short, 1,000 units and more from its
	   trigger: the nearest-only search found none, the console's change
	   loaded c1a0c new and the suit was gone, K13 PC); else the live one
	   nearest the route's last point */
	/* every trigger that leads there, in turn (c1a2b has two to c1a2c: the
	   first in a vent, K13 PC), then the live one nearest the route's last
	   point when the map's text names none */
	for( int pass = 0; me && pass < 2; pass++ )
	{
		for( int i = 1; i < svgame.numEntities; i++ )
		{
			const edict_t *e = &svgame.edicts[i];
			int           dk = 0;

			if( e->free || Q_strcmp( SV_GetString( e->v.classname ), "trigger_changelevel" ))
				continue;
			if( pass == 0 )
			{
				Q_strncpy( model, SV_GetString( e->v.model ), sizeof( model ));
				if( !Bot_LeadsTo( model, bot.to, lm, sizeof( lm )))
					continue;
			}
			else
			{
				if( best || bot.n <= 0 || e->v.solid != SOLID_TRIGGER )
					continue;
				VectorSet( last, bot.p[bot.n - 1].x, bot.p[bot.n - 1].y, bot.p[bot.n - 1].z );
				VectorAverage( e->v.absmin, e->v.absmax, c );
				if( VectorDistance( c, last ) >= Q_min( best_d, 1024.0f ))
					continue;
				best_d = VectorDistance( c, last );
				lm[0] = 0;
			}
			best = e;
			/* one the map fires (it has a name: HL gives a named change its
			   Use): fired as the map fires it, the user the one who set it
			   off (ent_fire's use: the game's UseChangeLevel, its landmark
			   and the inventory); its box is often a sliver nobody stands
			   in (c1a0e's, 12 high at a lift's top; c1a1c's, 3 by 2). HL
			   aborts it unless the user is inside the landmark's
			   transition volume ("Player isn't in the transition volume";
			   c1a1c's a1a2, the lift), so the user is put there first when
			   the user isn't */
			if( SV_GetString( e->v.targetname )[0] )
			{
				if( Bot_TransitionBox( lm, vmn, vmx )
					&& !( me->v.absmin[0] <= vmx[0] && me->v.absmax[0] >= vmn[0] && me->v.absmin[1] <= vmx[1]
					&& me->v.absmax[1] >= vmn[1] && me->v.absmin[2] <= vmx[2] && me->v.absmax[2] >= vmn[2] )
					&& Bot_StandIn( vmn, vmx, at, &dk ))
				{
					Bot_Say( "rp-bot: on %s put inside the transition volume %s at (%.0f %.0f %.0f)\n", bot.map, lm, at[0], at[1], at[2] );
					bot.moved_t = sv.time;
					Cbuf_AddText( va( "rp_setpos %.0f %.0f %.0f 0 %.0f %d\n", at[0], at[1], at[2], cl.viewangles[YAW], dk ));
				}
				Bot_Say( "rp-bot: on %s fired the level change to %s (%s)\n", bot.map, bot.to,
					SV_GetString( e->v.targetname ));
				Cbuf_AddText( va( "ent_fire %d use\n", NUM_FOR_EDICT( e )));
				return;
			}
			if( !Bot_StandIn( e->v.absmin, e->v.absmax, at, &dk ))
				Bot_Say( "rp-bot: on %s the level change to %s at (%.0f %.0f %.0f)-(%.0f %.0f %.0f) has no place to stand, duck or fall in\n",
					bot.map, bot.to, e->v.absmin[0], e->v.absmin[1], e->v.absmin[2], e->v.absmax[0], e->v.absmax[1], e->v.absmax[2] );
			else
			{
				Bot_Say( "rp-bot: on %s put inside the level change to %s at (%.0f %.0f %.0f)%s\n", bot.map, bot.to,
					at[0], at[1], at[2], dk ? ", ducked" : "" );
				bot.moved_t = sv.time;
				if( dk )
					Bot_Hold( "duck", &bot.ducking, 1 );
				Cbuf_AddText( va( "rp_setpos %.0f %.0f %.0f 0 %.0f %d\n", at[0], at[1], at[2], cl.viewangles[YAW], dk ));
				return;
			}
		}
	}
	bot.chg_t = 0.0;
	Bot_Say( "rp-bot: on %s no level change to %s to enter or fire: the console's change\n", bot.map, bot.to );
	Cbuf_AddText( va( "changelevel %s\n", bot.to ));
}

/* The long jump module, once the user has it (Xen's start): the movement
   code's own test (pm_shared: physinfo "slj" 1; ducking just begun,
   moving): 560 units a second across and 299 up, where a plain jump
   gives 320 and
   268. A player crosses Xen's islands with it (K13: the recording fell
   off c4a1e's route 14 times, a plain jump's reach assumed) */
static int Bot_LongJump( void )
{
	return svs.clients && Info_ValueForKey( svs.clients[0].physinfo, "slj" )[0] == '1';
}

/* the jump itself: the long one as a player makes it, crouch then jump
   in the next frame while running, else a plain jump */
static void Bot_Jump( void )
{
	if( Bot_LongJump( ))
	{
		Cbuf_AddText( "+duck\nwait\n+jump\nwait\n-jump\nwait\n-duck\n" );
		bot.ducking = 0;
	}
	else
		Cbuf_AddText( "+jump\nwait\n-jump\n" );
}

/* A door the route goes through at point `p` (a func_door or a rotating one
   whose box, 16 units wider, holds the point's hull middle): 2 while it
   moves, 1 still and shut (the hull doesn't fit at the point: an open door
   is as solid as a shut one), 0 none. A player at a door that a button, a
   lift or the story opens waits at it (K13, PC from c2a1: c2a1b's
   shaft_door_1, the button pressed, the user side-stepped at the shut door
   10 s and was put through it) */
static int Bot_DoorAt( edict_t *me, const botpoint_t *p )
{
	const float m[3] = { p->x, p->y, p->z + 36.0f };
	vec3_t      at;

	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];

		if( e->free || Q_strncmp( SV_GetString( e->v.classname ), "func_door", 9 ))
			continue;
		if( m[0] < e->v.absmin[0] - 16.0f || m[0] > e->v.absmax[0] + 16.0f || m[1] < e->v.absmin[1] - 16.0f
			|| m[1] > e->v.absmax[1] + 16.0f || m[2] < e->v.absmin[2] - 16.0f || m[2] > e->v.absmax[2] + 16.0f )
			continue;
		if( VectorLength( e->v.velocity ) > 1.0f || VectorLength( e->v.avelocity ) > 1.0f )
			return 2;
		Bot_Centre( p, 0.0f, at );
		return Bot_SolidFor( me, p, at ) ? 1 : 0;
	}
	return 0;
}

/* A route point hanging in the air over the floor the user stands on:
   nothing to stand on at its height down to the feet. A runner riding
   something (c1a4's ring, 40 over the floor all the way round) leaves
   such points; under one, the user is where it says (K13 PC: put on 18
   times round the ring, each time already under the point). A ledge's
   point has its floor at its height and is not this. Only with the user
   standing on something, off any ladder, for a point that isn't a
   climb's: a ladder's top hangs over the open shaft the user climbs, so
   mid-climb its points were "reached" and the user stepped off halfway up
   (K13 PC: c1a1d's first ladder, 70 under its top, fell 200 and was put
   on; 25 such falls in the run) */
static int Bot_InAirOver( edict_t *me, const botpoint_t *p, const vec3_t feet )
{
	vec3_t  a, b;
	trace_t tr;

	if( !( me->v.flags & FL_ONGROUND ) || me->v.movetype == MOVETYPE_FLY || p->act == ACT_CLIMB )
		return 0;

	VectorSet( a, p->x, p->y, p->z + 1.0f );
	VectorSet( b, p->x, p->y, feet[2] - 4.0f );
	tr = SV_Move( a, vec3_origin, vec3_origin, b, MOVE_NOMONSTERS, me, false );
	return !tr.startsolid && tr.endpos[2] < feet[2] + 8.0f;
}

/* A door straight ahead on the way to `to`, 48 units of the hull's walk: 2
   while it moves, 1 shut and still, else 0. A door between two points is
   not at either (K13 PC, c1a2: the soda room's doors, opened from inside
   as a scripted scientist runs out through their trigger once the player
   steps up; the bot was put on through them twice) */
static int Bot_DoorAhead( edict_t *me, const vec3_t to )
{
	vec3_t  dir, a1;
	trace_t tr;
	float   l;

	VectorSubtract( to, me->v.origin, dir );
	dir[2] = 0.0f;
	l = VectorLength( dir );
	if( l < 1.0f )
		return 0;
	VectorMA( me->v.origin, 48.0f / l, dir, a1 );
	tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, a1, MOVE_NOMONSTERS, me, false );
	if( tr.fraction >= 1.0f || !tr.ent || tr.ent == svgame.edicts
		|| Q_strncmp( SV_GetString( tr.ent->v.classname ), "func_door", 9 ))
		return 0;
	return VectorLength( tr.ent->v.velocity ) > 1.0f || VectorLength( tr.ent->v.avelocity ) > 1.0f ? 2 : 1;
}

/* Something to land on at point `p` now: a trace down from 18 over it to 40
   under it, moving things counted (a train, a platform). A jump or a drop
   onto a moving platform is made when the platform is there, as a player
   times it (K13, the emulator's c1a0e: zap1 to zap3 carry the user over a
   pit, the speedrunner jumped as each came; the bot jumped whenever, fell
   into the pit three times and was put on) */
static int Bot_LandingThere( edict_t *me, const botpoint_t *p, float t )
{
	vec3_t  a, b, lo = { -8.0f, -8.0f, 0.0f }, hi = { 8.0f, 8.0f, 8.0f };
	trace_t tr;
	int     near = 0;

	/* a moving brush (a train, a platform) near the landing: where it will be
	   when the user gets there, `t` s from now (its box moved on by its
	   velocity), as a player leads it; c1a0e's platforms circle the pit
	   and the landing is on one's edge, covered a moment at a time, so
	   the platform there at take-off has gone by the landing (K13 PC: 30
	   s waited, then fallen) */
	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];
		vec3_t         mn, mx;

		if( e->free || e->v.movetype != MOVETYPE_PUSH || e->v.solid != SOLID_BSP )
			continue;
		if( p->x < e->v.absmin[0] - 256.0f || p->x > e->v.absmax[0] + 256.0f || p->y < e->v.absmin[1] - 256.0f
			|| p->y > e->v.absmax[1] + 256.0f || p->z < e->v.absmin[2] - 128.0f || p->z > e->v.absmax[2] + 128.0f )
			continue;
		if( VectorLength( e->v.velocity ) < 1.0f )
			continue; // standing still: the trace below sees it
		near = 1;
		VectorMA( e->v.absmin, t, e->v.velocity, mn );
		VectorMA( e->v.absmax, t, e->v.velocity, mx );
		if( p->x > mn[0] + 8.0f && p->x < mx[0] - 8.0f && p->y > mn[1] + 8.0f && p->y < mx[1] - 8.0f
			&& p->z > mx[2] - 80.0f && p->z < mx[2] + 24.0f )
			return 1;
	}
	if( near )
		return 0;

	VectorSet( a, p->x, p->y, p->z + 18.0f );
	/* 80 down: a taught landing is where the runner was in the air (a vent's
	   mouth, ducked as the user went in: c1a2's floor is 42 under it, and
	   the 40 this first looked waited 30 s there, K13 PC); a platform
	   that comes and goes spans a pit deeper than that */
	VectorSet( b, p->x, p->y, p->z - 80.0f );
	/* water catches the user as well as a floor */
	if( SV_PointContents( b ) == CONTENTS_WATER || SV_PointContents( a ) == CONTENTS_WATER )
		return 1;
	tr = SV_Move( a, lo, hi, b, MOVE_NOMONSTERS, me, false );
	return tr.startsolid || tr.fraction < 1.0f;
}

/* A climb's way onto its ladder: on the ground, the nearest place of the
   nearest func_ladder that runs up toward the point (its box within 96
   units of the point across, reaching from the feet to the point's
   height), for the user to walk into, as a player does before climbing
   (K13, PC from c2a1: c2a1b's shaft ladders, the climb's point straight
   over the shaft's middle and the ladder on its wall; the user stood
   under the point 10 s, twice, never touching the ladder). 1 and `at`
   set, else 0. */
static int Bot_LadderFoot( const botpoint_t *p, const vec3_t feet, vec3_t at )
{
	float best = 96.0f * 96.0f;
	int   found = 0;

	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];
		float         x, y, dx, dy, d;

		if( e->free || Q_strcmp( SV_GetString( e->v.classname ), "func_ladder" ))
			continue;
		if( e->v.absmax[2] < p->z - 8.0f || e->v.absmin[2] > feet[2] + 72.0f )
			continue;
		x = Q_max( e->v.absmin[0], Q_min( p->x, e->v.absmax[0] ));
		y = Q_max( e->v.absmin[1], Q_min( p->y, e->v.absmax[1] ));
		dx = x - p->x;
		dy = y - p->y;
		d = dx * dx + dy * dy;
		if( d < best )
		{
			best = d;
			/* the nearest place of it, the point's height */
			at[0] = Q_max( e->v.absmin[0], Q_min( feet[0], e->v.absmax[0] ));
			at[1] = Q_max( e->v.absmin[1], Q_min( feet[1], e->v.absmax[1] ));
			at[2] = p->z;
			found = 1;
		}
	}
	return found;
}

/* Gordon stands on something that moves by itself (a lift, a train, the
   intro's tram): its velocity or its turning; or on a train no player
   drives (func_tracktrain's "no control", spawnflag 2: the intro's tram),
   stopped or not: its stops are the ride's, not the way's end (K13: at
   c0a0c's start the tram waited, the route ran along its track, and the
   user was put 6,430 units out of the tram onto the rails after 8 s) */
static int Bot_Riding( void )
{
	const edict_t *me = Bot_Player( );
	const edict_t *g = me ? me->v.groundentity : NULL;

	if( !g || g->free )
		return 0;
	if( VectorLength( g->v.velocity ) > 1.0f || VectorLength( g->v.avelocity ) > 1.0f )
		return 2; // under way
	return ( g->v.spawnflags & 2 ) && !Q_strcmp( SV_GetString( g->v.classname ), "func_tracktrain" );
}

static void Bot_Hold( const char *what, int *held, int want )
{
	if( want == *held )
		return;
	*held = want;
	Cbuf_AddText( va( "%c%s\n", want ? '+' : '-', what ));
}

/* the view toward a place, the pitch too when `pitch` (HL: down is positive) */
static void Bot_Face( const vec3_t eye, const vec3_t to, int pitch )
{
	vec3_t d;

	VectorSubtract( to, eye, d );
	cl.viewangles[YAW] = RAD2DEG( atan2f( d[1], d[0] ));
	if( pitch )
		cl.viewangles[PITCH] = -RAD2DEG( atan2f( d[2], sqrtf( d[0] * d[0] + d[1] * d[1] ) + 0.001f ));
	else
		cl.viewangles[PITCH] = 0.0f;
}

/* the monsters that aren't fought: the people on the side, the harmless
   and the ones bullets can't hurt (fought by the map's own means) */
static int Bot_Friendly( const char *c )
{
	static const char *friends[] = { "monster_scientist", "monster_sitting_scientist", "monster_barney", "monster_gman",
		"monster_generic", "monster_cockroach", "monster_rat", "monster_furniture", "monster_tentacle",
		"monster_barney_dead", "monster_scientist_dead", "monster_hgrunt_dead", "monster_hevsuit_dead" };

	if( Q_strncmp( c, "monster_", 8 ))
		return 1;
	for( int i = 0; i < (int)ARRAYSIZE( friends ); i++ )
		if( !Q_strcmp( c, friends[i] ))
			return 1;
	return 0;
}

/* the nearest live hostile monster in sight within 1500 units, or 0 */
static int Bot_Enemy( const vec3_t eye )
{
	int   best = 0;
	float best_d = 1500.0f * 1500.0f;

	for( int i = 1 + svs.maxclients; i < svgame.numEntities; i++ )
	{
		edict_t   *e = &svgame.edicts[i];
		vec3_t    mid, d;
		pmtrace_t tr;
		float     dd;
		int       skip = 0;

		if( e->free || !( e->v.flags & FL_MONSTER ) || e->v.deadflag != DEAD_NO || e->v.health <= 0.0f
			|| e->v.takedamage == DAMAGE_NO || Bot_Friendly( SV_ClassName( e )))
			continue;
		for( int k = 0; k < (int)ARRAYSIZE( bot.ignored ); k++ )
			skip |= bot.ignored[k] == i;
		if( skip )
			continue;
		VectorAverage( e->v.absmin, e->v.absmax, mid );
		VectorSubtract( mid, eye, d );
		dd = DotProduct( d, d );
		if( dd >= best_d )
			continue;
		tr = CL_TraceLine( (float *)eye, mid, PM_WORLD_ONLY );
		if( tr.fraction < 0.98f )
			continue;
		best_d = dd;
		best = i;
	}
	return best;
}

/* ---- the bosses (K13, R972) ----

   Two maps' way out waits on a boss's death: c4a3's (the Nihilanth: its
   death teleports the user to the petal whose trigger changes level to
   c5a1) and c4a2b's (the Gonarch: its last node breaks the floor to the
   level change). The whole taping of 2026-12-22 crossed both by assists,
   the end of the game unplayed. The game's own rules, read in its source
   (hlsdk dlls/nihilanth.cpp, bigmomma.cpp), say how each dies: the Gonarch
   is hurt only in hit group 1 (its sack); the Nihilanth's health stops at
   1 until its crystals are broken (each breakable's relay kills one
   recharger, `n_recharger<N>`), its head opens, and a hit in group 2 (the
   brain) lets the next shot kill. So: a boss fought only where the route
   reaches no exit, a crystal still feeding it shot first, the boss then at
   the middle of the hit box it is hurt in, taken from the engine's own
   boxes (Mod_HullForStudio, as the bullet's trace takes them); out of
   sight 2 s, the user is put on the nearest floor that sees it (an assist,
   as a put-on on a route is). Rule 0: a TAS plays a boss with a script of
   aims made by hand for one route; ours reads where the game hurts the
   boss and finds its own place to shoot from, for any route into it. */

/* the hit group a boss is hurt in, or 0 for no boss */
static int Bot_BossGroup( const char *c )
{
	if( !Q_strcmp( c, "monster_nihilanth" ))
		return 2;
	if( !Q_strcmp( c, "monster_bigmomma" ))
		return 1;
	return 0;
}

/* the middle of the first hit box of `group` on a studio monster, as the
   engine builds it for a bullet's trace (six planes a box, two to an axis
   of its bone; the bone's axes are its normals) */
static int Bot_HitboxMid( edict_t *e, int group, vec3_t out )
{
	model_t       *mod = SV_ModelHandle( e->v.modelindex );
	studiohdr_t   *h;
	mstudiobbox_t *bb;
	hull_t        *hull;
	vec3_t        size = { 0.0f, 0.0f, 0.0f };
	int           n = 0;

	if( !mod || mod->type != mod_studio || !( h = (studiohdr_t *)Mod_StudioExtradata( mod )))
		return 0;
	hull = Mod_HullForStudio( mod, e->v.frame, e->v.sequence, e->v.angles, e->v.origin, size, e->v.controller,
		e->v.blending, &n, e );
	if( !hull || n <= 0 || n > h->numhitboxes )
		return 0;
	bb = (mstudiobbox_t *)((byte *)h + h->hitboxindex );
	for( int i = 0; i < n; i++ )
	{
		const mplane_t *pl = hull[i].planes;

		if( bb[i].group != group )
			continue;
		VectorClear( out );
		for( int k = 0; k < 3; k++ )
			VectorMA( out, 0.5f * ( pl[2 * k].dist + pl[2 * k + 1].dist ), pl[2 * k].normal, out );
		return 1;
	}
	return 0;
}

/* the crystal nearest the user still feeding the Nihilanth: for each
   recharger left (an info_target `n_recharger<N>`, killed by its
   crystal's relay), the live breakable nearest it within 600 units; 0
   when none is left */
static int Bot_Feeder( const edict_t *boss, const vec3_t eye )
{
	int   best = 0;
	float best_d = 1e18f;

	if( Q_strcmp( SV_ClassName( boss ), "monster_nihilanth" ))
		return 0;
	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *r = &svgame.edicts[i];
		int           crystal = 0;
		float         cd = 600.0f * 600.0f;
		vec3_t        mid;

		if( r->free || Q_strncmp( SV_GetString( r->v.targetname ), "n_recharger", 11 ))
			continue;
		for( int j = 1; j < svgame.numEntities; j++ )
		{
			const edict_t *c = &svgame.edicts[j];
			float         dd;

			if( c->free || c->v.takedamage == DAMAGE_NO || c->v.health <= 0.0f || c->v.solid == SOLID_NOT
				|| Q_strcmp( SV_ClassName( c ), "func_breakable" ))
				continue;
			VectorAverage( c->v.absmin, c->v.absmax, mid );
			dd = VectorDistance2( mid, r->v.origin );
			if( dd < cd )
			{
				cd = dd;
				crystal = j;
			}
		}
		if( crystal )
		{
			const edict_t *c = &svgame.edicts[crystal];
			float         dd;

			VectorAverage( c->v.absmin, c->v.absmax, mid );
			dd = VectorDistance2( mid, eye );
			if( dd < best_d )
			{
				best_d = dd;
				best = crystal;
			}
		}
	}
	return best;
}

/* a floor in sight of `aim`, nearest it first and then nearest `from`:
   the standing hull dropped onto world floor (no water, no slope steeper
   than a ramp) at 300 to 1,500 units from it, and the line from its eye
   to `aim` clear of the world */
/* a shot from `eye` at `aim` reaches the target: the world's trace gets
   there, or ends inside the target's box [lo, hi] (a bullet traces the
   entities too and stops at the target first). Retape 3's c4a3: the third
   crystal's box centre lay inside the rock it is set in, no trace ever
   reached it, and 14 minutes went by with "no floor in sight" */
static int Bot_Sees( const vec3_t eye, const vec3_t aim, const vec3_t lo, const vec3_t hi )
{
	pmtrace_t pt = CL_TraceLine( (float *)eye, (float *)aim, PM_WORLD_ONLY );
	int       k;

	if( pt.fraction >= 0.98f )
		return 1;
	for( k = 0; k < 3; k++ )
		if( pt.endpos[k] < lo[k] - 4.0f || pt.endpos[k] > hi[k] + 4.0f )
			return 0;
	return 1;
}

/* how far a shot at a boss is taken from: the python is hit-scan, 8,192
   units, little spread; 6,000 keeps a margin (retape 3's c4a3 at 1,600:
   the crystal set high in the wall was in reach of no floor) */
#define BOT_BOSS_RANGE 6000.0f

/* the shot from `eye` at the boss `b` hits it in hit group `group`: the
   engine's own bullet trace (the world and every entity, the studio hit
   boxes), as the python's shot is traced. Retape 3's c4a3, fourth test:
   from 60 s to 100 s the shots took the Nihilanth from 833 to 1, then 120
   s more at 1: its health stays at 1 until a shot lands in group 2 (the
   brain, in the opened head), and the shots aimed at that box's middle hit
   the head around it first */
static int Bot_HitsGroup( edict_t *me, const vec3_t eye, const vec3_t aim, edict_t *b, int group )
{
	vec3_t  dir, end;
	trace_t tr;

	VectorSubtract( aim, eye, dir );
	VectorNormalize( dir );
	VectorMA( eye, 8192.0f, dir, end );
	tr = SV_Move( eye, vec3_origin, vec3_origin, end, MOVE_NORMAL, me, false );
	return tr.ent == b && tr.hitgroup == group;
}

/* a shot at the target lands where it must: for a boss whose health is
   at its floor, in its group (Bot_HitsGroup); else the world lets it through */
static int Bot_Lands( edict_t *me, const vec3_t eye, const vec3_t aim, const vec3_t lo, const vec3_t hi, edict_t *b,
	int group )
{
	if( b )
		return Bot_HitsGroup( me, eye, aim, b, group );
	return Bot_Sees( eye, aim, lo, hi );
}

static int Bot_Vantage( edict_t *me, const vec3_t aim, const vec3_t lo, const vec3_t hi, edict_t *b, int group,
	const vec3_t from, vec3_t spot )
{
	/* every floor in a 128-unit grid of columns within 2,000 units of the
	   target across, each column followed down through every floor it
	   passes, 1,000 units above the target to 4,500 below, within a shot's
	   reach (BOT_BOSS_RANGE). Retape 3's c4a3: rings at five radii and five
	   heights, each looking 400 units down, found no floor in sight of the
	   crystal set high in the wall (z 1,832; the arena's floor near -2,300)
	   for 14 minutes. Of those that see it, the nearest to where the user
	   is */
	/* Retape 5's c4a3 (2026-12-22): the Nihilanth at 1 health rose to 2,100
	   units over the user and stayed there 10 minutes, its head (group 2,
	   open on top) seen from no floor the search reached. It holds itself
	   at the height plus up to 1,000 (more each think it can't see the
	   user), under its map's ceiling (m_flMaxZ): the floors that see into
	   its head are the arena's high ones, above that ceiling, which a
	   search from 1,000 over the target never met. Now from 3,000 over,
	   2,600 across, twelve floors a column */
	float best_d = 1e18f, top = -1e9f;
	int   found = 0, tried = 0, seen = 0;

	for( int gx = -20; gx <= 20; gx++ )
		for( int gy = -20; gy <= 20; gy++ )
		{
			vec3_t start, end, eye;
			float  dx = gx * 128.0f, dy = gy * 128.0f;
			int    floors = 0;

			if( dx * dx + dy * dy > 2600.0f * 2600.0f )
				continue;
			VectorSet( start, aim[0] + dx, aim[1] + dy, aim[2] + 3000.0f );
			while( floors++ < 12 && start[2] > aim[2] - 4500.0f )
			{
				trace_t tr;
				int     c;
				float   dd;

				VectorSet( end, start[0], start[1], aim[2] - 4500.0f );
				tr = SV_MoveNoEnts( start, bot_stand_min, bot_stand_max, end, MOVE_NOMONSTERS, NULL );
				if( tr.allsolid || tr.fraction >= 1.0f )
					break;
				/* the next floor below: on from under this one */
				VectorCopy( tr.endpos, start );
				start[2] -= 80.0f;
				if( tr.startsolid || tr.plane.normal[2] < 0.7f )
					continue;
				c = SV_PointContents( tr.endpos );
				if( c == CONTENTS_SOLID || c == CONTENTS_WATER || c == CONTENTS_SLIME || c == CONTENTS_LAVA )
					continue;
				VectorSet( eye, tr.endpos[0], tr.endpos[1], tr.endpos[2] + 28.0f );
				tried++;
				if( tr.endpos[2] > top )
					top = tr.endpos[2];
				if( b && Bot_Sees( eye, aim, lo, hi ))
					seen++;
				if( VectorDistance( eye, aim ) >= BOT_BOSS_RANGE || !Bot_Lands( me, eye, aim, lo, hi, b, group ))
					continue;
				dd = VectorDistance2( tr.endpos, from );
				if( dd < best_d )
				{
					best_d = dd;
					VectorCopy( tr.endpos, spot );
					found = 1;
				}
			}
		}
	if( !found )
		Bot_Say( "rp-bot: the search for a vantage: %d floors tried, the highest at z %.0f, %d in sight of the aim, none "
			"landing in its group %d\n", tried, top, seen, group );
	return found;
}

/* The fight, each frame while a boss holds the way out: 1 while it goes
   on (the route waits), 0 when there is none to fight */
static int Bot_Boss( edict_t *me, double now )
{
	edict_t   *b;
	vec3_t    eye, aim, lo, hi;
	int       t;
	float     dist;

	if( !bot.short_route )
		return 0;
	/* looked for once a second: the Gonarch comes in after the user */
	if( !bot.boss && !bot.boss_dead_t && now - bot.boss_look_t >= 1.0 )
	{
		bot.boss_look_t = now;
		for( int i = 1 + svs.maxclients; i < svgame.numEntities; i++ )
		{
			edict_t *e = &svgame.edicts[i];
			int     g;

			if( e->free || !( e->v.flags & FL_MONSTER ) || e->v.deadflag != DEAD_NO || e->v.health <= 0.0f )
				continue;
			if(( g = Bot_BossGroup( SV_ClassName( e ))) == 0 )
				continue;
			bot.boss = i;
			bot.boss_group = g;
			bot.boss_t = bot.boss_seen_t = now;
			bot.boss_ammo_t = 0.0;
			bot.boss_target = 0;
			Bot_Say( "rp-bot: a %s holds %s's way out: fought, shot where it is hurt (hit group %d)\n",
				SV_ClassName( e ), bot.map, g );
			break;
		}
	}
	if( bot.boss_dead_t )
	{
		/* its death plays the map's own ending: 30 s for it, then the
		   route's rules (the no-route assist) again */
		if( now - bot.boss_dead_t >= 30.0 )
			return 0;
		bot.best_t = bot.point_t = now;
		return 1;
	}
	if( !bot.boss )
		return 0;
	b = &svgame.edicts[bot.boss];
	if( b->free || b->v.deadflag != DEAD_NO || b->v.health <= 0.0f )
	{
		Bot_Say( "rp-bot: the boss on %s is dead after %.0f s of fighting: the map's own ending plays\n", bot.map,
			now - bot.boss_t );
		bot.boss = 0;
		bot.boss_dead_t = now;
		Bot_Hold( "attack", &bot.attacking, 0 );
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		bot.best_t = bot.point_t = now;
		return 1;
	}
	/* 15 minutes at most: the assists then take the user on as before */
	if( now - bot.boss_t > 900.0 )
	{
		Bot_Say( "rp-bot: the boss on %s still alive after 15 minutes: left to the assists\n", bot.map );
		bot.boss = 0;
		bot.short_route = 0;
		Bot_Hold( "attack", &bot.attacking, 0 );
		return 0;
	}
	/* the python (hit-scan, 40 a shot, a narrow cone), its ammo given again
	   every 20 s as the run's start gives it */
	if( now - bot.boss_ammo_t >= 20.0 )
	{
		bot.boss_ammo_t = now;
		Cbuf_AddText( "impulse 101\nweapon_357\n" );
	}

	VectorAdd( me->v.origin, me->v.view_ofs, eye );
	t = Bot_Feeder( b, eye );
	if( t )
	{
		const edict_t *c = &svgame.edicts[t];

		VectorAverage( c->v.absmin, c->v.absmax, aim );
		VectorCopy( c->v.absmin, lo );
		VectorCopy( c->v.absmax, hi );
	}
	else
	{
		t = bot.boss;
		if( !Bot_HitboxMid( b, bot.boss_group, aim ))
			VectorAverage( b->v.absmin, b->v.absmax, aim );
		/* the hit box's middle, give or take: a shot that gets within 24
		   units of it is at the boss itself */
		VectorSet( lo, aim[0] - 24.0f, aim[1] - 24.0f, aim[2] - 24.0f );
		VectorSet( hi, aim[0] + 24.0f, aim[1] + 24.0f, aim[2] + 24.0f );
	}
	if( t != bot.boss_target )
	{
		bot.boss_target = t;
		bot.boss_seen_t = now;
		Bot_Say( "rp-bot: on %s shooting %s at (%.0f %.0f %.0f)\n", bot.map,
			t == bot.boss ? "the boss" : "a crystal that feeds it", aim[0], aim[1], aim[2] );
	}
	dist = VectorDistance( eye, aim );
	/* its health at the floor (1: the Nihilanth's until a shot lands in
	   group 2): only a shot the engine traces into the group counts */
	edict_t *exact = t == bot.boss && b->v.health <= 1.0f ? b : NULL;
	/* its health every 10 s of the fight, so a run's log says whether the
	   shots tell */
	if( now - bot.boss_say_t >= 10.0 )
	{
		bot.boss_say_t = now;
		Bot_Say( "rp-bot: on %s the boss at %.0f health after %.0f s, %s, %.0f units off; it at (%.0f %.0f %.0f), "
			"aimed at (%.0f %.0f %.0f)\n", bot.map, b->v.health, now - bot.boss_t,
			Bot_Lands( me, eye, aim, lo, hi, exact, bot.boss_group ) ? "in sight" : "out of sight", dist, b->v.origin[0], b->v.origin[1],
			b->v.origin[2], aim[0], aim[1], aim[2] );
	}
	Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
	if( Bot_Lands( me, eye, aim, lo, hi, exact, bot.boss_group ) && dist < BOT_BOSS_RANGE )
	{
		bot.boss_seen_t = now;
		Bot_Face( eye, aim, 1 );
		/* let go a quarter of each second: held through an empty clip,
		   the game clicks and never reloads */
		Bot_Hold( "attack", &bot.attacking, ((int)( now * 4.0 ) & 3 ) != 3 );
	}
	else
	{
		Bot_Hold( "attack", &bot.attacking, 0 );
		if( now - bot.boss_seen_t > 2.0 && now - bot.moved_t > 2.0 )
		{
			vec3_t spot;

			if( Bot_Vantage( me, aim, lo, hi, exact, bot.boss_group, me->v.origin, spot ))
			{
				botpoint_t p;

				memset( &p, 0, sizeof( p ));
				p.x = spot[0];
				p.y = spot[1];
				p.z = spot[2];
				bot.assists++;
				bot.total_assists++;
				Bot_Say( "rp-bot: assist %d on %s: the target out of sight: put on at (%.0f %.0f %.0f), %.0f units from it\n",
					bot.assists, bot.map, spot[0], spot[1], spot[2], VectorDistance( spot, aim ));
				Bot_PutOn( me, &p, spot );
			}
			else
			{
				Bot_Say( "rp-bot: on %s no floor in sight of the target at (%.0f %.0f %.0f)\n", bot.map, aim[0],
					aim[1], aim[2] );
			}
			bot.boss_seen_t = now;
		}
	}
	/* the fight is progress: no limit runs out on it */
	bot.best_t = bot.point_t = now;
	return 1;
}

/* A put-on (R791, c2a5d 2026-12-14: assist 4 put the user 516 units on and
   the game's clock never moved again, the run silent 300 s): the place is
   tested with the hull first, raised up to 72 units out of a floor or a
   ramp, else the route's point before it; and a second after, if the user
   stands in something solid anyway, the user is stepped back. Rule 0: a
   speedrun tool's teleport or a deathmatch bot's respawn trusts the spot;
   ours checks it with the engine's own trace, as the player's movement
   would. */
/* Whether the route leads to a level: "(end)" on the campaign's last map,
   where the game ends (cargo xtask hl-route writes it; c5a1's one
   changelevel is the landmark back to c4a3, and a skip "ahead" to it sent
   the run round the two maps for six hours, 2026-12-15). */
static int Bot_Next( void )
{
	return bot.to[0] && bot.to[0] != '(';
}

/* Whether a put-on at point `at` (1-based) on `map` came just before an
   engine stop in an earlier attempt of this run: the runner lists them in
   -rpavoid as "map:point;..." when it resumes (R791: c2a5d's point 13,
   516 units on, stopped the engine twice, the same save and route walking
   into it each time). A command-line word, as the engine's other options:
   the runner's C library has no getenv (ADR-0039 rules 6 and 7). */
static int Bot_Avoided( const char *map, int at )
{
	static char list[256];
	static int  have = -1;
	char        want[48];

	if( have < 0 )
		have = Sys_GetParmFromCmdLine( "-rpavoid", list ) ? 1 : 0;
	if( !have )
		return 0;
	Q_snprintf( want, sizeof( want ), "%s:%d;", map, at );
	return Q_stristr( list, want ) != NULL;
}

/* The map's level changes that lead anywhere but where the route goes:
   the bot never walks into one. The fourth whole run's c2a2f: its next
   point after the arrival was the train ride's far end, and the straight
   way there ran through the trigger back to c2a2e, 2 s in, twice, and the
   loop rule broke it only on the third entry (30 minutes of play gone).
   Read from the map's own entities (its trigger_changelevel brushes), so
   every map is covered, not only the one that showed it. */
#define BOT_BACKS 8
static struct { vec3_t mins, maxs; char map[32]; } bot_back[BOT_BACKS];
static int bot_backs;

/* the quoted value after `key` in one entity's text [b, e), or "" */
static void Bot_Key( const char *b, const char *e, const char *key, char *out, size_t size )
{
	const char *s = b;
	size_t     kl = Q_strlen( key );

	out[0] = 0;
	while(( s = Q_strstr( s, "\"" )) && s < e )
	{
		const char *k = s + 1, *ke = Q_strstr( k, "\"" ), *v, *ve;

		if( !ke || ke >= e )
			return;
		v = Q_strstr( ke + 1, "\"" );
		if( !v || v >= e )
			return;
		ve = Q_strstr( v + 1, "\"" );
		if( !ve || ve >= e )
			return;
		if((size_t)( ke - k ) == kl && !Q_strnicmp( k, key, kl ))
		{
			size_t n = Q_min((size_t)( ve - v - 1 ), size - 1 );

			memcpy( out, v + 1, n );
			out[n] = 0;
			return;
		}
		s = ve + 1;
	}
}

static void Bot_Backs( void )
{
	const char *s = sv.worldmodel ? sv.worldmodel->entities : NULL;

	bot_backs = 0;
	while( s && ( s = Q_strstr( s, "{" )) && bot_backs < BOT_BACKS )
	{
		const char *e = Q_strstr( s, "}" );
		char       cls[64], map[32], model[16];
		int        n;

		if( !e )
			break;
		Bot_Key( s, e, "classname", cls, sizeof( cls ));
		Bot_Key( s, e, "map", map, sizeof( map ));
		Bot_Key( s, e, "model", model, sizeof( model ));
		n = model[0] == '*' ? Q_atoi( model + 1 ) : -1;
		if( !Q_stricmp( cls, "trigger_changelevel" ) && map[0] && Q_stricmp( map, bot.to ) && n > 0
			&& n < sv.worldmodel->numsubmodels )
		{
			VectorCopy( sv.worldmodel->submodels[n].mins, bot_back[bot_backs].mins );
			VectorCopy( sv.worldmodel->submodels[n].maxs, bot_back[bot_backs].maxs );
			Q_strncpy( bot_back[bot_backs].map, map, sizeof( bot_back[0].map ));
			bot_backs++;
		}
		s = e + 1;
	}
}

/* the level change (other than the route's) within `near` units of the box
   across the floor (any way: a wall can turn the walk, c2a2f's held the
   user at one x while the user went north, where a look along the way
   to the point missed the trigger), whose brush `to` is not in, or -1 */
static int Bot_IntoBack( edict_t *me, const vec3_t to, float near )
{
	vec3_t lo, hi;
	int    i, k;

	for( i = 0; i < bot_backs; i++ )
	{
		int in = 1, hit = 1;

		for( k = 0; k < 3; k++ )
		{
			lo[k] = me->v.absmin[k] - ( k < 2 ? near : 0.0f );
			hi[k] = me->v.absmax[k] + ( k < 2 ? near : 0.0f );
			if( hi[k] < bot_back[i].mins[k] || lo[k] > bot_back[i].maxs[k] )
				hit = 0;
			if( to[k] < bot_back[i].mins[k] - 16.0f || to[k] > bot_back[i].maxs[k] + 16.0f )
				in = 0;
		}
		if( hit && !in )
			return i;
	}
	return -1;
}

static void Bot_Assist( const botpoint_t *p, float d )
{
	edict_t *me = Bot_Player( );

	/* the same point assisted three times in a row and never got past (the
	   full run's c3a1b: put on at point 40, raised clear, eight times in a
	   row): whatever holds the user there (a wall between it and the next,
	   a door that needs the route's other way) holds the user again, so on
	   to the first clear point past it, a few ahead at most, or the
	   route's level change at its end */
	bot.same_n = bot.same_at == bot.at ? bot.same_n + 1 : 1;
	bot.same_at = bot.at;
	if( bot.same_n >= 3 && me )
	{
		int k, ahead = -1;

		for( k = bot.at + 1; k < bot.n && k <= bot.at + 5; k++ )
		{
			vec3_t c;

			Bot_Centre( &bot.p[k], 0.0f, c );
			if( !Bot_SolidFor( me, &bot.p[k], c ))
			{
				ahead = k;
				break;
			}
		}
		if( ahead >= 0 )
		{
			Bot_Say( "rp-bot: point %d of %d on %s assisted three times in a row without getting past it: on at point %d\n",
				bot.at + 1, bot.n, bot.map, ahead + 1 );
			bot.at = ahead;
			p = &bot.p[ahead];
			bot.same_at = ahead;
			bot.same_n = 0;
		}
		else if( Bot_Next( ) && bot.at + 6 >= bot.n )
		{
			bot.assists++;
			bot.total_assists++;
			Bot_Say( "rp-bot: assist %d on %s: point %d assisted three times in a row, nothing clear past it: changed level to %s\n",
				bot.assists, bot.map, bot.at + 1, bot.to );
			bot.forced_t = sv.time;
			bot.same_n = 0;
			Bot_ForceChange( );
			return;
		}
		else if( bot.at + 1 < bot.n )
		{
			/* nothing clear in the next five, the end too far to change level
			   (K13's taping, 2026-12-22, c2a2g's point 50: the route's
			   point 50 units under the floor the user stands on now, a
			   lift parked up, so every put-on raised the user clear onto
			   it, 10 units outside the reach test's height, eleven
			   times): another put-on is proven useless, so the point
			   counts as reached and the user walks for the next, its
			   leg's use made as a reached point makes it */
			if( p->last && bot.leg[p->leg].end == END_USE )
				Cbuf_AddText( "+use\nwait\nwait\n-use\n" );
			Bot_Say( "rp-bot: point %d of %d on %s assisted three times in a row, nothing clear past it: counted reached, on for point %d\n",
				bot.at + 1, bot.n, bot.map, bot.at + 2 );
			bot.at++;
			bot.same_at = bot.at;
			bot.same_n = 0;
			return;
		}
	}

	/* a put-on that stopped the engine before is never made again: on to
	   the map the route leads to, an assist like any other */
	if( Bot_Avoided( bot.map, bot.at + 1 ) && Bot_Next( ))
	{
		bot.assists++;
		bot.total_assists++;
		Bot_Say( "rp-bot: assist %d on %s: point %d's put-on stopped the engine before: changed level to %s\n",
			bot.assists, bot.map, bot.at + 1, bot.to );
		bot.forced_t = sv.time;
		Bot_ForceChange( );
		return;
	}

	/* a put-on at the route's last point, its level change, takes the change
	   itself (K13's whole taping, 2026-12-22: c1a0e's point 68, the top of
	   a lift the user never rode, put the user in mid air in the trigger;
	   the user fell through it into c1a0c's way back, then c1a0e's, ten
	   times before the user fell clear, and the in-between maps never
	   stood still long enough to save). The forced change, as the paths
	   above make it, lands the user where the next map starts the user,
	   standing. */
	if( Bot_Next( ) && bot.at + 1 >= bot.n )
	{
		bot.assists++;
		bot.total_assists++;
		Bot_Say( "rp-bot: assist %d on %s: point %d is the level change: changed level to %s\n",
			bot.assists, bot.map, bot.at + 1, bot.to );
		Bot_WhyNoChange( );
		bot.forced_t = sv.time;
		Bot_ForceChange( );
		return;
	}
	vec3_t  at;
	int     lift = 0;

	Bot_Centre( p, 0.0f, at );
	if( me )
	{
		/* raised out of a floor or a ramp; a low point no more than a
		   step (its roof is a vent's: over it is outside the vent) */
		while( lift <= ( p->low ? 18 : 72 ) && Bot_SolidFor( me, p, at ))
		{
			lift += p->low ? 6 : 18;
			Bot_Centre( p, (float)lift, at );
		}
		if( lift > ( p->low ? 18 : 72 ))
			lift = 73;
		if( lift > 72 )
		{
			/* the point is in something solid (the full run: c3a1a's
			   point 30, put back at 29 a dozen times and walked into the
			   same place each time): on to the first point after it that
			   is clear, a few ahead at most; only if none is, back to the
			   one before */
			int k, ahead = -1;

			for( k = bot.at + 1; k < bot.n && k <= bot.at + 4; k++ )
			{
				vec3_t c;

				Bot_Centre( &bot.p[k], 0.0f, c );
				if( !Bot_SolidFor( me, &bot.p[k], c ))
				{
					ahead = k;
					break;
				}
			}
			if( ahead >= 0 )
			{
				Bot_Say( "rp-bot: point %d of %d on %s is inside something solid: put on at point %d\n",
					bot.at + 1, bot.n, bot.map, ahead + 1 );
				bot.at = ahead;
				p = &bot.p[ahead];
				Bot_Centre( p, 0.0f, at );
				lift = 0;
			}
			else if( bot.at + 1 >= bot.n && Bot_Next( ))
			{
				/* the route's end (its level change's middle) in something solid:
				   put back before it, the user walks into the same place
				   (the full run's c3a1a, 20 times in 8 minutes): on to the
				   map it leads to */
				bot.assists++;
				bot.total_assists++;
				Bot_Say( "rp-bot: assist %d on %s: the route's end is inside something solid: changed level to %s\n",
					bot.assists, bot.map, bot.to );
				bot.forced_t = sv.time;
				Bot_ForceChange( );
				return;
			}
			else if( bot.at > 0 )
			{
				const botpoint_t *b = &bot.p[bot.at - 1];
				Bot_Say( "rp-bot: point %d of %d on %s is inside something solid: put back at point %d\n",
					bot.at + 1, bot.n, bot.map, bot.at );
				Bot_Centre( b, 0.0f, at );
				p = b;
			}
		}
	}
	bot.assists++;
	bot.total_assists++;
	Bot_Say( "rp-bot: assist %d on %s: put %.0f units on, at point %d of %d (%.0f %.0f %.0f)%s%s\n", bot.assists,
		bot.map, d, bot.at + 1, bot.n, at[0], at[1], p->z, lift && lift <= 72 ? ", raised clear" : "",
		p->low ? ", ducked" : "" );
	Bot_PutOn( me, p, at );
	bot.assist_t = sv.time;
	bot.assist_from = bot.at > 0 ? bot.at - 1 : 0;
}

/* The game's clock watched by the real one (R791): the bot's own timers
   and its heartbeat run on game time, so a game whose clock stopped (a
   pause, a server stuck in a frame's physics, a load that never ended)
   silenced all of them and the run ended at the runner's 300 s with no
   word why. Real time instead: 20 s with the game's clock still, the
   state said (paused, the server's and the client's state, where the
   user is, whether in something solid) and the pause lifted; 40 s, the
   last autosave loaded; 80 s, on to the next map; 120 s, the run ends
   with its report. Each a counted assist. */
int RP_TapeOwns( void );

static void Bot_Watch( edict_t *me )
{
	static double seen = -1.0, since;
	static int    stage;
	double        still;

	/* a taped run's segment, and its save and load, are the tape's: the
	   watch starts again when the bot has the game (RP_TapeOwns) */
	if( RP_TapeOwns( ))
	{
		seen = sv.time;
		since = host.realtime;
		stage = 0;
		return;
	}
	if( sv.time != seen )
	{
		if( stage )
			Bot_Say( "rp-bot: the game's clock goes again (%.0f s still)\n", host.realtime - since );
		seen = sv.time;
		since = host.realtime;
		stage = 0;
		return;
	}
	still = host.realtime - since;
	if( stage == 0 && still > 20.0 )
	{
		stage = 1;
		Bot_Say( "rp-bot: the game's clock stopped at %.1f for 20 s of real time on %s: paused %d, server state %d, client state %d, active %d, at (%.0f %.0f %.0f), in something solid %d\n",
			sv.time, bot.map, sv.paused, sv.state, cls.state, CL_Active( ), me ? me->v.origin[0] : 0.0f,
			me ? me->v.origin[1] : 0.0f, me ? me->v.origin[2] : 0.0f, me ? Bot_Solid( me, me->v.origin ) : -1 );
		if( sv.paused )
			Cbuf_AddText( "pause\n" );
	}
	else if( stage == 1 && still > 40.0 )
	{
		stage = 2;
		bot.assists++;
		bot.total_assists++;
		Bot_Say( "rp-bot: assist %d on %s: the game's clock still for 40 s: the last autosave loaded\n", bot.assists,
			bot.map );
		Cbuf_AddText( "load autosave\n" );
	}
	else if( stage == 2 && still > 80.0 && Bot_Next( ))
	{
		stage = 3;
		bot.assists++;
		bot.total_assists++;
		Bot_Say( "rp-bot: assist %d on %s: the game's clock still for 80 s: changed level to %s\n", bot.assists,
			bot.map, bot.to );
		Bot_ForceChange( );
	}
	else if( stage >= 2 && still > 120.0 )
	{
		stage = 4;
		Bot_Say( "rp-bot: gave up on %s: the game's clock never went again; the run ends\n", bot.map );
		Cbuf_AddText( "quit\n" );
	}
}

void RP_Bot( void )
{
	edict_t *me = Bot_Player( );
	double  now;
	vec3_t  feet, eye, to;

	Bot_Watch( me );
	/* why the bot can't act, logged when it changes: a client stuck after a
	   load shows in the live log instead of as silence (R782) */
	{
		static int why_last = -1;
		int        why = !me ? 1 : !CL_Active( ) ? 2 : !sv.name[0] ? 3 : 0;
		if( why != why_last && ( why || why_last > 0 ))
			Bot_Say( "rp-bot: %s\n", why == 1 ? "no player" : why == 2 ? "the client isn't active (loading or paused)" :
				why == 3 ? "no map" : "playing again" );
		why_last = why;
		if( why )
			return;
	}
	now = sv.time;
	/* the same map with the clock gone back: a load (a death's reload, or
	   an autosave's), which restores an earlier game time; every timer of
	   the bot is moved with it, or the stuck clock and the map's limit
	   wait out the gap and the bot stands still (the 6 hours in c2a5d,
	   2026-12-14) */
	if( bot.map[0] && !Q_stricmp( sv.name, bot.map ) && now + 0.5 < bot.last_t )
	{
		double back = bot.last_t - now;
		Bot_Say( "rp-bot: on %s the game was loaded (the clock %.0f s back), at point %d of %d (%.0f %.0f %.0f)\n",
			bot.map, back, bot.at + 1, bot.n, me->v.origin[0], me->v.origin[1], me->v.origin[2] );
		bot.t0 -= back;
		bot.best_t = now;
		bot.point_t = now;
		bot.beat_t = now;
		bot.enemy_since -= back;
		bot.pressed_until = 0.0;
		if( bot.forced_t )
			bot.forced_t -= back;
		bot.started = 0; // god mode and the weapons again: a load restores the player
		bot.assist_t = 0.0; // a put-on before the load is the load's to undo
		bot.moved_t = 0.0;
		/* the route rejoined where the load put the user: the point nearest the
		   user at or before where the bot was (a load only goes back).
		   Kept where it was, the bot walked for a point the save never
		   reached, and the assist that followed put the user 516 units on,
		   the put-on that stopped the engine twice on c2a5d (R791,
		   2026-12-14) */
		{
			int   i, best = 0;
			float bd = 1e30f;

			for( i = 0; i <= bot.at && i < bot.n; i++ )
			{
				float dx = bot.p[i].x - me->v.origin[0];
				float dy = bot.p[i].y - me->v.origin[1];
				float dz = bot.p[i].z - me->v.origin[2];
				float d = dx * dx + dy * dy + dz * dz;

				if( d < bd )
				{
					bd = d;
					best = i;
				}
			}
			if( best != bot.at )
			{
				Bot_Say( "rp-bot: on %s the route rejoined at point %d of %d (%.0f units from him), not %d\n",
					bot.map, best + 1, bot.n, sqrtf( bd ), bot.at + 1 );
				bot.at = best;
				bot.best_d = 1e9f;
			}
		}
		/* three loads on one visit: something on the route reloads the
		   game each time it is walked (c2a5d's pressure plates fire a
		   player_loadsaved, 2026-12-14): on to the map the route leads
		   to, an assist like any other; the route's own way round them
		   is the route's fix */
		if( ++bot.loads >= 3 && Bot_Next( ))
		{
			bot.assists++;
			bot.total_assists++;
			bot.forced_t = now;
			Bot_Say( "rp-bot: assist %d on %s: the map reloaded %d times (a trap on the route), changed level to %s\n",
				bot.assists, bot.map, bot.loads, bot.to );
			Bot_ForceChange( );
			return;
		}
	}
	/* a death, logged once with where (the game's reload follows) */
	{
		static int dead;
		if( me->v.health <= 0.0f && !dead )
			Bot_Say( "rp-bot: died on %s at point %d of %d (%.0f %.0f %.0f)\n", sv.name, bot.at + 1, bot.n,
				me->v.origin[0], me->v.origin[1], me->v.origin[2] );
		dead = me->v.health <= 0.0f;
	}
	/* a map entered: its route */
	if( Q_stricmp( sv.name, bot.map ))
	{
		int ways;

		if( bot.map[0] )
		{
			Bot_Say( "rp-bot: %s left for %s after %.1f s, %d assists, from (%.0f %.0f %.0f)\n", bot.map, sv.name,
				bot.last_t - bot.t0, bot.assists, bot.last_at[0], bot.last_at[1], bot.last_at[2] );
			Q_strncpy( bot_prev, bot.map, sizeof( bot_prev ));
		}
		Q_strncpy( bot.map, sv.name, sizeof( bot.map ));
		Q_strncpy( bot.from, bot_prev[0] ? bot_prev : "(start)", sizeof( bot.from ));
		Bot_Load( bot.map, bot.from, me->v.origin );
		/* already past the route's first points (a teleport as the map
		   loaded, c4a1's): started where the user stands */
		if( bot.have )
			Bot_Rejoin( me, 0, 8, "entered past its start" );
		Bot_Backs( );
		if( bot_backs )
			Bot_Say( "rp-bot: %s: %d level change%s the route doesn't take, kept clear of\n", bot.map, bot_backs,
				bot_backs > 1 ? "s" : "" );
		bot.t0 = now;
		bot.moved_t = 0.0; // the clock starts again with each map
		bot.started = 0;
		bot.assists = 0;
		bot.same_at = -1;
		bot.same_n = 0;
		bot.enemy = 0;
		bot.maps++;
		memset( bot.ignored, 0, sizeof( bot.ignored ));
		bot.point_t = now;
		bot.no_fights = 0;
		bot.forced_t = 0.0;
		bot.untaken = 0;
		bot.beat_t = now;
		bot.loads = 0;
		bot.best_t = now;
		bot.best_d = 1e9f;
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		Bot_Hold( "duck", &bot.ducking, 0 );
		Bot_Hold( "attack", &bot.attacking, 0 );
		/* the campaign's last map: the game ends here (its ending plays
		   by itself), and so does the run, its report said */
		if( !Q_stricmp( bot.to, "(end)" ))
		{
			Bot_Say( "rp-bot: the game's end reached: %s, the campaign's last map, after %d maps and %d assists; the run ends\n",
				bot.map, bot.maps, bot.total_assists );
			Cbuf_AddText( "quit\n" );
			bot.to[0] = 0;
			return;
		}
		/* a fourth entry the same way whose route leads straight back where
		   it came from: no skip breaks it (the skip is the way back), so
		   the run ends with the two maps named, never goes round them. The
		   fourth, not the third: a pair where the other map's way on does
		   differ (run 5's c1a1c and c1a1d) is broken by that map's own
		   third entry, below, first. */
		ways = Bot_Way( bot.map, bot.from );
		if( ways >= 4 && Bot_Next( ) && !Q_stricmp( bot.to, bot.from ))
		{
			Bot_Say( "rp-bot: going round: %s and %s lead only to each other (entered a fourth time); the run ends\n",
				bot.map, bot.from );
			Cbuf_AddText( "quit\n" );
			bot.to[0] = 0;
			return;
		}
		if( ways >= 3 && Bot_Next( ) && Q_stricmp( bot.to, bot.from ))
		{
			bot.assists++;
			bot.total_assists++;
			bot.forced_t = now; // again in 30 s if it doesn't take
			Bot_Say( "rp-bot: assist %d on %s: entered from %s a third time (a loop), changed level to %s\n",
				bot.assists, bot.map, bot.from, bot.to );
			Bot_ForceChange( );
			return;
		}
	}
	/* moved further in one look than any run or fall could (2000 units a
	   second, the engine's top speed), with no load and no put-on of the
	   bot's own: the map teleported the user; the route rejoined ahead */
	else if( bot.have && now >= bot.last_t && now - bot.moved_t > 1.0 )
	{
		float far = 160.0f + 2000.0f * (float)( now - bot.last_t );

		if( VectorDistance( me->v.origin, bot.last_at ) > far )
			Bot_Rejoin( me, bot.at, bot.n, "teleported" );
	}
	/* landed from a fall: on from the route's point the user landed by,
	   if it is ahead (a fall that took the user past points,
	   c1a1c's shaft) */
	if(( me->v.flags & FL_ONGROUND ) && bot.in_air && bot.have )
		Bot_Rejoin( me, bot.at + 1, bot.at + 9, "landed ahead" );
	bot.in_air = !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel == 0 && me->v.velocity[2] < -300.0f;
	/* a change made by putting the user in its trigger that didn't take */
	if( bot.chg_t > 0.0 && now - bot.chg_t > 3.0 )
	{
		bot.chg_t = 0.0;
		Bot_Say( "rp-bot: on %s the level change's trigger didn't take: changed level to %s\n", bot.map, bot.to );
		Cbuf_AddText( va( "changelevel %s\n", bot.to ));
	}
	/* what the user carries, 3 s into each map (the transition restores the
	   player a few frames after the map spawns the user: read sooner, the
	   suit and weapons looked lost and found again, K13 PC): the suit
	   (WEAPON_SUIT, bit 31) and how many weapons, so a run shows the user
	   plays the game a player does (suitless for a whole run unseen
	   before) */
	if( !bot.carry_said && now - bot.t0 > 3.0 )
	{
		unsigned w = (unsigned)me->v.weapons;
		int      n = 0;

		bot.carry_said = 1;
		for( int b = 1; b < 31; b++ )
			n += ( w >> b ) & 1;
		Bot_Say( "rp-bot: carrying on %s: suit %s, %d weapons, health %.0f, armor %.0f\n", bot.map,
			( w >> 31 ) & 1 ? "yes" : "no", n, me->v.health, me->v.armorvalue );
	}
	bot.last_t = now;
	bot.carry = (unsigned)me->v.weapons;
	bot.carry_hp = me->v.health;
	bot.carry_ap = me->v.armorvalue;
	VectorCopy( me->v.origin, bot.last_at );
	/* a second in: god mode (only if off: it toggles; 2026-12-12). Nothing
	   given: the suit and the weapons are picked up as a player picks them
	   up (Bot_Grab, the route's suit leg). Given every map ("give
	   item_suit", "impulse 101": the suit, every weapon, a battery),
	   c1a0d's locker suit couldn't be taken by a player who wore one, so
	   the multisource it fires never fired and Barney's airlock stayed
	   shut (a forced level change every run), and the intro was drawn with
	   a HUD and weapons the game has none of there: the X51v would have
	   been timed on another game (K13 PC, armor up 15 a map from c0a0).
	   Claude's call: a real playthrough's inventory, god mode kept as the
	   user asked */
	if( !bot.started )
	{
		if( now - bot.t0 < 1.0 )
			return;
		bot.started = 1;
		Cbuf_AddText( "sv_cheats 1\nsv_enttools_enable 1\nvolume 0.05\nMP3Volume 0\n" );
		if( !( me->v.flags & FL_GODMODE ))
			Cbuf_AddText( "god\n" );
		bot.best_t = now;
	}
	/* a second after a put-on: in something solid anyway (a moving wall,
	   a door shut on the spot), stepped back to the route's point before */
	if( bot.assist_t > 0.0 && now - bot.assist_t >= 1.0 )
	{
		int k, ahead = -1;

		bot.assist_t = 0.0;

		if( Bot_Solid( me, me->v.origin ))
		{
			bot.stuck_n = bot.stuck_at == bot.assist_from ? bot.stuck_n + 1 : 1;
			bot.stuck_at = bot.assist_from;
		}
		/* the same put-on ending in something solid a third time (the
		   full run's c3a1b: put on at point 29, carried 300 units into a
		   wall by something moving, stepped back to 28 and put on again
		   for the map's whole 15 minutes): on to the first point past it
		   that is clear, or the level change at the route's end */
		if( Bot_Solid( me, me->v.origin ) && bot.stuck_n >= 3 )
		{
			for( k = bot.assist_from + 2; k < bot.n && k <= bot.assist_from + 6; k++ )
			{
				vec3_t c;

				Bot_Centre( &bot.p[k], 0.0f, c );
				if( !Bot_SolidFor( me, &bot.p[k], c ))
				{
					ahead = k;
					break;
				}
			}
			bot.stuck_n = 0;
			if( ahead >= 0 )
			{
				const botpoint_t *b = &bot.p[ahead];
				vec3_t           c;

				Bot_Say( "rp-bot: the put-on at point %d ended in something solid three times: put on at point %d\n",
					bot.assist_from + 2, ahead + 1 );
				bot.at = ahead;
				bot.best_d = 1e9f;
				bot.best_t = now;
				Bot_Centre( b, 0.0f, c );
				Bot_PutOn( me, b, c );
			}
			else if( Bot_Next( ))
			{
				bot.assists++;
				bot.total_assists++;
				bot.forced_t = now;
				Bot_Say( "rp-bot: assist %d on %s: the put-on ended in something solid three times and nothing ahead is clear: changed level to %s\n",
					bot.assists, bot.map, bot.to );
				Bot_ForceChange( );
			}
		}
		else if( Bot_Solid( me, me->v.origin ) && bot.assist_from < bot.n )
		{
			const botpoint_t *b = &bot.p[bot.assist_from];
			vec3_t           c;

			Bot_Say( "rp-bot: stuck in something solid after the put-on at (%.0f %.0f %.0f): stepped back to point %d\n",
				me->v.origin[0], me->v.origin[1], me->v.origin[2], bot.assist_from + 1 );
			bot.at = bot.assist_from;
			Bot_Centre( b, 0.0f, c );
			Bot_PutOn( me, b, c );
		}
	}
	/* a heartbeat every 30 s of play: where the user is, so a live log
	   shows a stall's place, and its silence means the engine
	   stopped (R782) */
	/* every 2 s in a map's first 10 s, where a level change straight
	   back shows its way (c2a2f to c2a2e in 5.5 s, the fourth whole run) */
	/* the place each second of play, short (K13: `cargo xtask hl-bot-map`
	   draws the walk on the map from above, so a run is looked at map by
	   map for a wall walked into again and again) */
	if( now - bot.walk_t >= 1.0 || now < bot.walk_t )
	{
		bot.walk_t = now;
		Bot_Say( "rp-bot: walk %s %.0f %.0f %.0f\n", bot.map, me->v.origin[0], me->v.origin[1], me->v.origin[2] );
	}
	if( now - bot.beat_t >= ( now - bot.t0 <= 10.0 ? 2.0 : 30.0 ))
	{
		bot.beat_t = now;
		Bot_Say( "rp-bot: on %s %.0f s in, point %d of %d, at (%.0f %.0f %.0f), %d assists\n", bot.map, now - bot.t0,
			bot.at + 1, bot.n, me->v.origin[0], me->v.origin[1], me->v.origin[2], bot.assists );
	}
	/* never stuck forever, whatever holds the user (fights that keep coming,
	   a route that loops, a level change that didn't take): 5 minutes
	   with no new route point, 45 on one map in all, or a forced change
	   that left the user here 30 s on, goes on to the map its route
	   leads to, counted and logged. Counted from the last point, not the
	   map's start: a flat 15 minutes cut c3a2a's 370-point route 5
	   points from its end while the user was still making ground (K13,
	   2026-12-22) */
	if( Bot_Next( ) && (( !bot.forced_t && ( now - bot.point_t > 300.0 || now - bot.t0 > 2700.0 ))
		|| ( bot.forced_t && now - bot.forced_t > 30.0 )))
	{
		/* three forced changes in a row that didn't take: the level it
		   leads to can't be loaded from here, and another try is the
		   same; the run ends with its report instead of looping (R782) */
		if( bot.forced_t && ++bot.untaken >= 3 )
		{
			Bot_Say( "rp-bot: gave up on %s: the change to %s didn't take 3 times; the run ends\n", bot.map,
				bot.to );
			Cbuf_AddText( "quit\n" );
			bot.to[0] = 0;
			return;
		}
		bot.assists++;
		bot.total_assists++;
		Bot_Say( "rp-bot: assist %d on %s: %s after %.0f s at point %d of %d, changed level to %s\n", bot.assists,
			bot.map, bot.forced_t ? "the level change didn't take" : "the map held him too long", now - bot.t0,
			bot.at + 1, bot.n, bot.to );
		bot.forced_t = now;
		Bot_ForceChange( );
		return;
	}
	/* a boss that holds the way out: fought before any route or assist */
	if( Bot_Boss( me, now ))
		return;
	if( !bot.have || bot.at >= bot.n )
	{
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		/* riding something that moves by itself (c0a0e's tram, which has
		   no route and ends the map itself): the ride is the way on, so
		   no level change is forced while it moves (K13: the taped run
		   forced c0a0e's at 10 s and skipped the ride's end) */
		/* (only while it moves: the intro's tram, stopped at c0a0e's end,
		   held a map with no route for 30 minutes) */
		if( Bot_Riding( ) == 2 )
			bot.best_t = now;
		/* no route here, or a route walked to its end without the level
		   changing (a generated route that stops short: c1a1d's two
		   points, run 1 of the whole campaign): the maps' exception files
		   are to come (7h9), so 10 s, then on to the map it leads to,
		   counted as an assist */
		if( Bot_Next( ) && !bot.forced_t && now - bot.best_t > 10.0 )
		{
			bot.forced_t = now; // again in 30 s if it doesn't take
			bot.assists++;
			bot.total_assists++;
			Bot_Say( "rp-bot: assist %d on %s: %s, changed level to %s\n", bot.assists, bot.map,
				bot.have ? "the route ended short" : "no route", bot.to );
			Bot_ForceChange( );
		}
		return;
	}

	VectorCopy( me->v.origin, feet );
	feet[2] += me->v.mins[2];
	VectorAdd( me->v.origin, me->v.view_ofs, eye );

	/* a fight first: the nearest hostile in sight, at most 8 s each (then
	   left to the map: one bullets can't hurt) */
	if( bot.enemy )
	{
		edict_t *e = &svgame.edicts[bot.enemy];

		if( e->free || e->v.deadflag != DEAD_NO || e->v.health <= 0.0f )
			bot.enemy = 0;
		else if( now - bot.enemy_since > 8.0 )
		{
			bot.ignored[bot.ignored_at++ % ARRAYSIZE( bot.ignored )] = bot.enemy;
			bot.enemy = 0;
		}
	}
	/* fights hold the stuck clock, so they get 30 s a route point: past
	   that the user walks on, firing at nothing, till the next
	   point */
	if( !bot.no_fights && now - bot.point_t > 30.0 && now - bot.best_t < 1.0 && bot.enemy )
	{
		bot.no_fights = 1;
		bot.enemy = 0;
		Bot_Say( "rp-bot: fights held point %d of %d on %s 30 s: walking on\n", bot.at + 1, bot.n, bot.map );
	}
	if( !bot.enemy && !bot.no_fights )
	{
		bot.enemy = Bot_Enemy( eye );
		if( bot.enemy )
		{
			bot.enemy_since = now;
			Bot_Say( "rp-bot: fighting a %s on %s\n", SV_ClassName( &svgame.edicts[bot.enemy] ), bot.map );
		}
	}
	if( bot.enemy )
	{
		edict_t *e = &svgame.edicts[bot.enemy];
		vec3_t  mid;

		VectorAverage( e->v.absmin, e->v.absmax, mid );
		Bot_Face( eye, mid, 1 );
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		Bot_Hold( "attack", &bot.attacking, 1 );
		/* a fight is progress of its own: the stuck clock waits */
		bot.best_t = now;
		return;
	}
	Bot_Hold( "attack", &bot.attacking, 0 );

	/* a weapon lying near the way, as a player picks up what the user passes */
	if( Bot_Grab( me, feet, eye, now ))
		return;

	/* the next point */
	{
		const botpoint_t *p = &bot.p[bot.at];
		float            dxy, dz, d;
		int              riding = 0, door = 0;

		to[0] = p->x;
		to[1] = p->y;
		to[2] = p->z;
		dxy = sqrtf(( to[0] - feet[0] ) * ( to[0] - feet[0] ) + ( to[1] - feet[1] ) * ( to[1] - feet[1] ));
		dz = to[2] - feet[2];
		d = sqrtf( dxy * dxy + dz * dz );

		/* reached: 24 units across and a step's height (ladders and
		   water: 40 up or down) */
		/* (a drop: reached once over it and below where it starts; the
		   route's feet and the hull's can differ by a step) */
		/* a point more than 24 over the feet is not reached from under it:
		   c1a2's crouch-jump through a window 33 up (the runner's
		   jump, then the crouch on the sill) was taken as reached from
		   the floor below, never jumped, and the user walked into the
		   wall under it, put on twice (K13 PC). Ladders and water keep
		   48 */
		if((( p->act == ACT_DROP || p->act == ACT_SLIDE ) && dxy < 48.0f && dz > -40.0f )
			|| ( dxy < 32.0f && (( p->act == ACT_CLIMB || p->act == ACT_SWIM ) ? fabsf( dz ) < 48.0f : ( dz < 24.0f && dz > -40.0f )))
			|| ( dxy < 32.0f && dz >= 24.0f && dz < 80.0f && p->act != ACT_JUMP && Bot_InAirOver( me, p, feet ))
			/* driving a train: its track, not the user, decides how near it
			   passes (c1a4's ring 28 off the runner's point 52; missed,
			   the tram went on round, put back 5,285 units, K13 PC) */
			|| ( bot.drive_t && dxy < 96.0f && fabsf( dz ) < 48.0f ))
		{
			if( p->last )
			{
				const botleg_t *l = &bot.leg[p->leg];

				if( l->end == END_USE )
				{
					vec3_t aim = { l->aim[0], l->aim[1], l->aim[2] };
					vec3_t off;

					/* within reach first: the game's use finds what is in 64
					   units of the middle (PlayerUse's sphere, its
					   centre's distance); the route's last point can be
					   further (a speedrun's point a stride short of the
					   button: c1a2's lift button 79 units off, the doors
					   never opened, put on at them, K13 PC). The user
					   steps toward it, 6 s at most */
					VectorSubtract( aim, me->v.origin, off );
					if( DotProduct( off, off ) > 56.0f * 56.0f )
					{
						if( !bot.use_t || now < bot.use_t )
							bot.use_t = now;
						if( now - bot.use_t < 6.0 )
						{
							Bot_Face( eye, aim, 1 );
							Bot_Hold( "forward", &bot.forward, 1 );
							bot.best_t = now;
							return;
						}
					}
					bot.use_t = 0.0;
					Bot_Face( eye, aim, 1 );
					Cbuf_AddText( "+use\nwait\nwait\n-use\n" );
					Bot_Say( "rp-bot: used what leg %d ends at on %s\n", p->leg + 1, bot.map );
				}
			}
			if( p->act == ACT_LIFT )
			{
				bot.lift_t = now;
				bot.lift_moved = 0;
				bot.lift_use_t = 0.0;
			}
			bot.at++;
			bot.best_d = 1e9f;
			bot.best_t = now;
			bot.point_t = now;
			bot.no_fights = 0;
			if( bot.at >= bot.n )
			{
				/* the last leg's end: its trigger's middle (the level change
				   or a trigger) */
				const botleg_t *l = &bot.leg[bot.legs ? bot.legs - 1 : 0];
				const botpoint_t *e = &bot.p[bot.n - 1];

				/* a level change the map fires (the chain the user set going:
				   c1a1c's lift, its doors shut, then the change): the
				   user stands where the change takes the user from, 30
				   s at most, then the level-change assist */
				if( bot.legs && l->end == END_WAIT )
				{
					Bot_Hold( "forward", &bot.forward, 0 );
					Bot_RoundOff( );
					if( !bot.end_wait_t || now < bot.end_wait_t )
					{
						bot.end_wait_t = now;
						Bot_Say( "rp-bot: on %s waiting for the level change\n", bot.map );
					}
					bot.best_t = now;
					if( now - bot.end_wait_t > 30.0 && !bot.forced_t )
					{
						bot.at = bot.n - 1;
						Bot_Assist( e, 0.0f );
					}
					return;
				}

				/* reached already and the user is still here: the level change
				   doesn't fire on a touch (c4a1's is use-only, spawnflags 2,
				   fired by the map's own script): the level-change assist.
				   Appended again, the middle was reached each frame, the
				   route grew to 609 points in 30 s and every one counted as
				   progress (K13, 2026-12-22) */
				if( bot.legs && l->end != END_USE && fabsf( e->x - l->aim[0] ) < 1.0f
					&& fabsf( e->y - l->aim[1] ) < 1.0f ) // across only: it is appended at the floor
				{
					bot.at = bot.n - 1;
					if( !bot.forced_t ) // once: a change in flight is waited for
						Bot_Assist( e, 0.0f );
				}
				else if( bot.legs && l->end != END_USE && bot.n < BOT_POINTS )
				{
					botpoint_t *q = &bot.p[bot.n++];

					/* its middle across, at the floor of the route's last point:
					   the middle's height (c1a0d's airlock, 42 over the
					   feet) is not reached from the floor under it, and the
					   user stood a unit short of the trigger till the
					   change was forced (K13 PC) */
					q->x = l->aim[0];
					q->y = l->aim[1];
					q->z = Q_min( l->aim[2], e->z );
					q->act = ACT_WALK;
					q->leg = (byte)( bot.legs - 1 );
					q->last = 0;
				}
			}
			return;
		}

		/* progress, or riding something that moves (a lift, a train) */
		riding = Bot_Riding( );

		/* a train the user drives (func_tracktrain without "no control": c1a4's
		   ring, the rails of c2a2): a player takes its controls with use
		   and moves its speed a notch with each press of forward or back
		   (CBasePlayer's train controls, a quarter of its top speed a
		   notch). The user stops walking, faces the point, and taps:
		   forward while it stands (use when a tap moves nothing: the
		   controls taken), more while it brings the user closer, back
		   while it takes unattended (slower, then reversed). The
		   route's points along the track are passed as before (K13 PC:
		   c1a4's runner drove the tram round the ring; the bot walked
		   under its route, put on 18 times) */
		{
			const edict_t *g = me->v.groundentity;

			if( g && !g->free && !( g->v.spawnflags & 2 ) && dxy > 128.0f
				&& !Q_strcmp( SV_GetString( g->v.classname ), "func_tracktrain" ))
			{
				float sp = g->v.speed;

				if( !bot.drive_t )
				{
					bot.drive_t = now;
					bot.drive_d = d;
					bot.drive_try = 0;
					Bot_Say( "rp-bot: on %s driving %s toward point %d\n", bot.map,
						SV_GetString( g->v.targetname ), bot.at + 1 );
				}
				Bot_Hold( "forward", &bot.forward, 0 );
				Bot_RoundOff( );
				Bot_Face( eye, to, 0 );
				if( now >= bot.tap_t )
				{
					const char *tap = NULL;

					if( fabsf( sp ) < 1.0f )
						tap = ( bot.drive_try++ & 1 ) ? "+use\nwait\n-use\n" : "+forward\nwait\n-forward\n";
					else if( d > bot.drive_d + 48.0f )
					{
						tap = sp > 0.0f ? "+back\nwait\n-back\n" : "+forward\nwait\n-forward\n";
						bot.drive_d = d;
					}
					else if( sp > 0.0f && sp < 300.0f )
						tap = "+forward\nwait\n-forward\n";
					else if( sp < 0.0f && sp > -300.0f )
						tap = "+back\nwait\n-back\n";
					if( tap )
					{
						Cbuf_AddText( tap );
						bot.tap_t = now + 0.6;
					}
				}
				if( d < bot.drive_d )
					bot.drive_d = d;
				if( d < bot.best_d - 16.0f || fabsf( sp ) < 1.0f )
				{
					bot.best_d = Q_min( d, bot.best_d );
					bot.best_t = now;
				}
				/* 120 s on a train that brings the user no closer: as a ride */
				if( now - bot.best_t > 120.0 )
				{
					Bot_Say( "rp-bot: on %s driving brought him no closer to point %d in 120 s\n", bot.map, bot.at + 1 );
					Bot_Assist( p, d );
					bot.best_t = now;
					bot.best_d = 1e9f;
				}
				return;
			}
			bot.drive_t = 0.0;
		}
		/* a ride is progress only while it brings the user closer; one that
		   doesn't is given longer than a walk (a lift's or a train's way
		   round), not forever: the full run stood 600 s and more on
		   c3a1a's point 30, on something moving that went nowhere, every
		   frame counted as progress and no assist made */
		if( d < bot.best_d - 16.0f )
		{
			bot.best_d = Q_min( d, bot.best_d );
			bot.best_t = now;
		}
		/* a door on the way that moves is progress; one shut and still
		   is given 30 s, use pressed at it (below), as a player waits for
		   what a button sent for */
		if( p->act == ACT_DOOR || now - bot.best_t > 1.0 )
			door = Bot_DoorAt( me, p );
		if( !door && now - bot.best_t > 1.0 )
			door = Bot_DoorAhead( me, to );
		if( door == 2 )
			bot.best_t = now;
		/* a ride, while it moves, is waited out (K13: the c0a0 trams carried the
		   user away from the route's next point for over 45 s, and the user
		   was put off the tram 25 times in the intro): 240 s, longer than
		   any ride in the game, then as before (c3a1a's mover that went
		   nowhere for 600 s still ends) */
		if( now - bot.best_t > ( riding ? 240.0 : door ? 30.0 : 10.0 ))
		{
			if( riding )
				Bot_Say( "rp-bot: on %s a ride brought him no closer to point %d in 240 s\n", bot.map, bot.at );
			Bot_Assist( p, d );
			bot.best_t = now;
			bot.best_d = 1e9f;
			return;
		}

		/* the way on runs into a level change the route doesn't take
		   (c2a2f's back to c2a2e): put on at the point instead */
		{
			int b = Bot_IntoBack( me, to, 32.0f );

			if( b >= 0 )
			{
				Bot_Say( "rp-bot: on %s the way to point %d runs into the level change to %s: put on\n", bot.map,
					bot.at + 1, bot_back[b].map );
				Bot_Assist( p, d );
				bot.best_t = now;
				bot.best_d = 1e9f;
				return;
			}
		}

		/* a drop or a jump down that no run off the edge reaches: the
		   speedrunner crossed it at a speed the strafing built, the bot
		   runs at 320. From the takeoff (the point before), a jump's 268
		   units a second up, then the fall at the game's gravity of 800,
		   carries the user 320 units a second across; a landing further
		   than that (and a step's slack) is put on, an assist, before the
		   user falls short into whatever the map does with a fall. c4a1's
		   arrival: 1,500 units down onto an island 1,840 away; walked
		   off, the user fell into "deathfall" (a player_loadsaved) and
		   the map was skipped (K13, 2026-12-22). Rule 0: a TAS replays
		   the strafe; the bot works out from the engine's own physics
		   which gaps it can't cross, so no map needs a script for its
		   long jumps. */
		if(( p->act == ACT_DROP || p->act == ACT_JUMP ) && bot.at > 0 )
		{
			const botpoint_t *o = &bot.p[bot.at - 1];
			float            h = o->z - p->z;
			float            gx = p->x - o->x, gy = p->y - o->y;
			float            ox = o->x - feet[0], oy = o->y - feet[1];

			if( h > 64.0f && ox * ox + oy * oy < 64.0f * 64.0f )
			{
				float up = Bot_LongJump( ) ? 299.0f : 268.0f, across = Bot_LongJump( ) ? 560.0f : 320.0f;
				float t = ( up + sqrtf( up * up + 2.0f * 800.0f * h )) / 800.0f;
				float reach = across * t + 32.0f;
				float gap = sqrtf( gx * gx + gy * gy );

				if( gap > reach )
				{
					Bot_Say( "rp-bot: on %s point %d is %.0f units across and %.0f down from the last: a run off the edge reaches %.0f; put on\n",
						bot.map, bot.at + 1, gap, h, reach );
					Bot_Assist( p, d );
					bot.best_t = now;
					bot.best_d = 1e9f;
					return;
				}
			}
		}

		/* falling off the route: in the air, falling, more than 200 units
		   under both the point the user left and the one the user walks
		   for, and none of the put-ons this second: whatever sent the
		   user over (a jump the route marked at the speedrunner's
		   takeoff, made 120 units early; an edge the trace above didn't
		   see), the user is put on the point before the map's own fall
		   catches the user (c4a1's "deathfall" sheet lies at z -704, its
		   islands near 150; three reloads skipped the map, K13
		   2026-12-22). A safety net under every route, not a fix per
		   gap. */
		/* ...unless the route itself goes down there: one of its next 8 points,
		   within 768 across, no higher than 64 over the feet. The user
		   fell ahead, not off (K13, the emulator's c1a1c: down the shaft's
		   slide the user missed the ladder the speedrunner caught halfway
		   and fell to the floor the route walks next; 223 under the
		   ladder's point, the user was put back up onto it) */
		{
			float below = Q_min( p->z, bot.at > 0 ? bot.p[bot.at - 1].z : p->z ) - 200.0f;
			int   ahead = 0;

			for( int k = bot.at + 1; k < bot.n && k <= bot.at + 8 && !ahead; k++ )
			{
				float kx = bot.p[k].x - feet[0], ky = bot.p[k].y - feet[1];

				ahead = bot.p[k].z <= feet[2] + 64.0f && kx * kx + ky * ky < 768.0f * 768.0f;
			}
			if( !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel == 0 && me->v.velocity[2] < -200.0f
				&& feet[2] < below && !ahead && now - bot.moved_t > 1.0 )
			{
				Bot_Say( "rp-bot: on %s falling off the route at (%.0f %.0f %.0f), %.0f under point %d: put on\n",
					bot.map, feet[0], feet[1], feet[2], below + 200.0f - feet[2], bot.at + 1 );
				Bot_Assist( p, d );
				bot.best_t = now;
				bot.best_d = 1e9f;
				return;
			}
		}

		/* an edge ahead with nothing under it down to the point's height (a
		   step's slack): a gap, whatever the route calls the point (the
		   speedrun's c4a1 tags the 262-unit jump between two islands
		   "walk"; walked off, the user fell into "deathfall"). The
		   player's own hull, 20 units on toward the point, traced down;
		   water counts as a floor. Jumped when the engine's jump (268 up,
		   gravity 800, 320 across) reaches the point, else put on, an
		   assist. A drop or a stair has floor at the point's height, so it
		   is walked as before. */
		if(( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2 && p->act != ACT_CLIMB && p->act != ACT_SWIM
			&& p->act != ACT_LIFT && dxy > 48.0f && !riding )
		{
			float h = feet[2] - p->z;

			if( h > -40.0f )
			{
				vec3_t  a0, a1;
				trace_t tr;

				a0[0] = me->v.origin[0] + 20.0f * ( to[0] - feet[0] ) / dxy;
				a0[1] = me->v.origin[1] + 20.0f * ( to[1] - feet[1] ) / dxy;
				a0[2] = me->v.origin[2] + 2.0f;
				VectorCopy( a0, a1 );
				a1[2] -= 2.0f + Q_max( h, 0.0f ) + 72.0f;
				tr = SV_Move( a0, me->v.mins, me->v.maxs, a1, MOVE_NOMONSTERS, me, false );
				if( !tr.startsolid && tr.fraction >= 1.0f )
				{
					int c = SV_PointContents( tr.endpos );

					if( c != CONTENTS_WATER && c != CONTENTS_SLIME && c != CONTENTS_LAVA )
					{
						float up = Bot_LongJump( ) ? 299.0f : 268.0f, across = Bot_LongJump( ) ? 560.0f : 320.0f;
						float t = ( up + sqrtf( up * up + 1600.0f * Q_max( h, -44.0f ))) / 800.0f;
						float reach = across * t;

						if( dxy <= reach )
						{
							if( now >= bot.pressed_until )
							{
								bot.pressed_until = now + 0.5;
								Bot_Face( eye, to, 0 );
								Bot_Hold( "forward", &bot.forward, 1 );
								Bot_Jump( );
								Bot_Say( "rp-bot: on %s a gap before point %d (%.0f across, %.0f down): jumped\n",
									bot.map, bot.at + 1, dxy, h );
							}
						}
						/* seen 20 units before the edge, the middle can go 16 past it
						   before the user falls: the user runs on to the lip,
						   as a player does, and jumps once it reaches (K13 PC,
						   c1a3a: 209 across, the jump 195 from where the user
						   saw the gap, put on; the route's jump is from the
						   edge) */
						else if( dxy <= reach + 48.0f )
						{
							Bot_Face( eye, to, 0 );
							Bot_Hold( "forward", &bot.forward, 1 );
						}
						else
						{
							Bot_Say( "rp-bot: on %s a gap before point %d (%.0f across, %.0f down) no jump reaches (%.0f): put on\n",
								bot.map, bot.at + 1, dxy, h, reach );
							Bot_Assist( p, d );
							bot.best_t = now;
							bot.best_d = 1e9f;
							return;
						}
					}
				}
			}
		}

		/* at a lift's point the user waits for the lift as a player does
		   (K13: c1a0e's zap3 point reached, the user walked straight on
		   toward the level change 550 units above and fell into the pit
		   under it): standing still until it has carried the user and
		   stopped, its use pressed every 2 s while it hasn't moved (many
		   lifts start so), 30 s at most, then on as before */
		if( bot.lift_t > 0.0 )
		{
			int r = Bot_Riding( );

			if( now - bot.lift_t > 30.0 || now < bot.lift_t || ( bot.lift_moved && r != 2 ))
				bot.lift_t = 0.0;
			else
			{
				if( r == 2 )
					bot.lift_moved = 1;
				else if( now - bot.lift_use_t > 2.0 )
				{
					bot.lift_use_t = now;
					Cbuf_AddText( "+use\nwait\nwait\n-use\n" );
				}
				bot.best_t = now;
				Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
				return;
			}
		}

		/* a jump or a drop whose landing isn't there now (a platform
		   that comes and goes): the user waits at the edge, 30 s
		   at most */
		if(( p->act == ACT_JUMP || p->act == ACT_DROP || p->act == ACT_SLIDE || p->act == ACT_LIFT ) && dxy > 48.0f
			&& dxy < 256.0f && ( me->v.flags & FL_ONGROUND ) && bot.land_go != bot.at + 1
			&& !( Bot_LandingThere( me, p, dxy / 250.0f + 0.3f ) && ( bot.land_go = bot.at + 1 )))
		{
			if( !bot.land_wait_t || now < bot.land_wait_t )
				bot.land_wait_t = now;
			if( now - bot.land_wait_t < 30.0 )
			{
				if( !bot.land_said )
					Bot_Say( "rp-bot: on %s point %d's landing isn't there: waiting for it\n", bot.map, bot.at + 1 );
				bot.land_said = 1;
				bot.best_t = now;
				Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
				return;
			}
		}
		else
		{
			bot.land_wait_t = 0.0;
			bot.land_said = 0;
		}

		/* a door opening ahead, near: the user waits still for
		   it, not side-stepping off the way */
		if( door == 2 && dxy < 128.0f )
		{
			Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
			return;
		}

		/* a ride under way, its next point far across: the user stands and
		   rides (walking on inside the tram, as a person wouldn't, took
		   the user to its walls and doors) */
		if( riding && dxy > 256.0f )
		{
			Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
			return;
		}

		/* how: a climb or a swim aimed from the feet, as its point is a place
		   for the feet (K13, the emulator's c1a1d: aimed from the eyes
		   at a ladder's top, 64 units above the feet, the eyes came
		   level with it while the feet were still 30 under, and on a
		   ladder looking down climbs down: the user hung there until put
		   on, three ladders in the one map) */
		if( p->act == ACT_CLIMB && me->v.movetype != MOVETYPE_FLY && ( me->v.flags & FL_ONGROUND ))
		{
			vec3_t lad;

			float lx, ly;

			/* on the ground for a climb: into the ladder first (over its
			   box already, at the point as before) */
			if( Bot_LadderFoot( p, feet, lad ) && ( lx = lad[0] - feet[0], ly = lad[1] - feet[1], lx * lx + ly * ly >= 1.0f ))
				Bot_Face( feet, lad, 1 );
			else
				Bot_Face( feet, to, 1 );
		}
		else if( me->v.movetype == MOVETYPE_FLY && p->z > feet[2] - 8.0f )
		{
			/* on a ladder, the point up or level with the user (its top's point
			   reached, the floor beyond it next): aimed from the feet, 32
			   over it, so the user climbs on and over the lip. A floor
			   point's level look on a ladder does nothing; the user slid
			   down it a unit a second (K13, the emulator's c1a1d, put on
			   at its second ladder's top after 10 s) */
			vec3_t over = { to[0], to[1], to[2] + 32.0f };

			Bot_Face( feet, over, 1 );
		}
		else if( p->act == ACT_CLIMB || p->act == ACT_SWIM || me->v.movetype == MOVETYPE_FLY )
			Bot_Face( feet, to, 1 );
		else
			Bot_Face( eye, to, 0 );
		Bot_Hold( "duck", &bot.ducking, p->low == 1 );
		Bot_Hold( "forward", &bot.forward, 1 );
		Bot_Round( me, feet, to, dxy, riding, p, now );
		if( p->act == ACT_JUMP && dxy < 120.0f && ( me->v.flags & FL_ONGROUND ) && now >= bot.pressed_until )
		{
			bot.pressed_until = now + 0.5;
			/* up into a low place (a vent, under a pipe): the crouch jump, up
			   standing, then ducked in the air, which lifts the feet 18
			   more (63 against 45); jumped ducked the user rose 45 and
			   fell back under c1a2's 42-unit vents, put on six times (K13,
			   the emulator) */
			/* the low mark on the jump or on the point at its landing (a
			   taught route writes the landing, then the runner's crouch
			   there: c1a2's vents, put on five times, K13 PC) */
			int low = p->low;

			if( !low && bot.at + 1 < bot.n && bot.p[bot.at + 1].low )
			{
				const botpoint_t *q = &bot.p[bot.at + 1];
				float qx = q->x - p->x, qy = q->y - p->y, qz = q->z - p->z;

				low = qx * qx + qy * qy + qz * qz < 48.0f * 48.0f;
			}
			if( low )
			{
				Cbuf_AddText( "-duck\nwait\nwait\n+jump\nwait\nwait\nwait\n+duck\nwait\n-jump\n" );
				bot.ducking = 1;
			}
			/* a short hop stays a plain jump: the long one would carry the
			   user 560 units a second past a near landing */
			else if( dxy > 96.0f )
				Bot_Jump( );
			else
				Cbuf_AddText( "+jump\nwait\n-jump\n" );
		}
		if( p->act == ACT_BREAK && now - bot.best_t > 2.0 )
			Cbuf_AddText( "+attack\nwait\n-attack\n" );
		/* a door or anything close ahead: use, once a second */
		if(( p->act == ACT_DOOR || door == 1 || now - bot.best_t > 3.0 ) && now >= bot.pressed_until )
		{
			bot.pressed_until = now + 1.0;
			Cbuf_AddText( "+use\nwait\n-use\n" );
		}
	}
}
