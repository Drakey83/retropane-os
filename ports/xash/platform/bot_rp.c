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
	int         ducking, forward, attacking, backing;
	double      yield_until;       // giving way to one of the side until
	int         yield_n;           // times given way for this point
	int         break_crowbar;     // the crowbar taken out to break, put back after
	double      train_look_t; // a train carrying the user on: when the route is next looked along
	double      ride_still_t;      // when the no-control train the user stands on last stood still from
	int         ride_still_g, ride_still_said;
	double      swim_look_t;       // the last look for a point the water carried the user past
	double      arm_t;             // the last choice of a weapon for a fight
	double      duck_until;        // ducked under a low way the route didn't mark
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
	double      fine_jump_t;       // -rpbotfine: the jump reckoning last printed
	int         why;               // -rpbotfine: the line the walk last returned at (0: on through)
	double      runup_t;           // backing off for a jump's run-up since (0: not)
	int         runup_at;          // the jump point the run-up was for (one a point)
	int         edge_said;         // the enemy fought when a braking at a drop was last said
	int         ceil_said;         // the point a ceiling over the ladder was last said at
	int         land_waited;       // the point (+1) whose landing land_wait_t's wait is for (30 s a point, whole)
	float       runup_d;           // how far from its landing the run-up began
	double      walk_t;            // the place last said (the walk line)
	int         in_air;            // falling fast last frame (a landing rejoins ahead)
	double      land_wait_t;       // waiting since for a landing to come (a platform)
	double      use_t;             // stepping since toward a button out of reach
	double      end_wait_t;        // waiting since at a route's end for the map to change level
	double      drive_t;           // driving a train since (0: not)
	double      break_t;           // hitting a breakable in the way since (0: not)
	int         grab;              // the weapon the user is walking to pick up (0: none)
	double      grab_since, grab_look_t;
	int         grab_left[32], grab_left_at; // given up on (6 s each)
	int         grab_said;         // the last weapon whose pass was said
	unsigned    carry;             // the weapons bits on the last frame played (bit 31 the suit)
	double      chg_t;             // a level change forced through its trigger at (0: none)
	char        chg_lm[64];        // that change's landmark, for the console's change after it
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

	bot.n = bot.legs = bot.at = bot.land_go = bot.yield_n = bot.runup_at = bot.land_waited = 0;
	bot.runup_t = 0.0;
	bot.yield_until = 0.0;
	bot.end_wait_t = bot.drive_t = bot.chg_t = 0.0;
	bot.chg_lm[0] = 0;
	bot.carry_said = 0;
	bot.break_crowbar = 0;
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

/* For a fight, the best weapon the user carries that can fire: HL's own
   "weapon_<name>" commands, weakest to strongest, for each the user has
   (pev->weapons' bits); CBasePlayer:SelectItem refuses one that can't
   deploy (CanDeploy: no ammo), so the last that takes is the one held.
   The bot never chose: the last picked up was held (grenades, tripmines),
   and c2a3b's fights held each point 30 s, 12 put-ons (K13 PC pc15).
   Explosives aren't chosen. Again each 5 s of a fight, as ammo runs out. */
static void Bot_Arm( edict_t *me )
{
	static const struct
	{
		int        bit;
		const char *name;
	} order[] = {
		{ 1, "weapon_crowbar" }, { 2, "weapon_9mmhandgun" }, { 11, "weapon_hornetgun" },
		{ 6, "weapon_crossbow" }, { 3, "weapon_357" }, { 7, "weapon_shotgun" },
		{ 4, "weapon_9mmAR" }, { 9, "weapon_gauss" }, { 10, "weapon_egon" },
	};

	bot.arm_t = sv.time;
	for( size_t i = 0; i < ARRAYSIZE( order ); i++ )
		if( me->v.weapons & ( 1 << order[i].bit ))
			Cbuf_AddText( va( "%s\n", order[i].name ));
}

/* the breaking over: the button let go, the weapon the user held before back */
static void Bot_BreakDone( void )
{
	if( bot.break_t )
		Bot_Hold( "attack", &bot.attacking, 0 );
	if( bot.break_crowbar )
		Cbuf_AddText( "lastinv\n" );
	bot.break_crowbar = 0;
	bot.break_t = 0.0;
}

/* the side-step let go wherever the walk is (a fight, a wait, no route) */
static void Bot_RoundOff( void )
{
	Bot_Hold( "moveleft", &bot.left, 0 );
	Bot_Hold( "moveright", &bot.right, 0 );
	bot.round_side = 0;
	bot.blocked_said = 0;
	Bot_BreakDone( );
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

/* Bot_Clear for the ducked hull with its feet `up` over the feet */
static int Bot_ClearDucked( edict_t *me, const vec3_t dir, float up, float len )
{
	vec3_t  a0, a1;
	trace_t tr;

	/* room to rise there, from ducked where the user stands */
	VectorCopy( me->v.origin, a1 );
	a1[2] += me->v.mins[2] - bot_duck_min[2];
	VectorCopy( a1, a0 );
	a0[2] += up;
	tr = SV_Move( a1, bot_duck_min, bot_duck_max, a0, MOVE_NORMAL, me, false );
	if( tr.startsolid || tr.fraction < 1.0f )
		return 0;
	a1[0] = a0[0] + dir[0] * len;
	a1[1] = a0[1] + dir[1] * len;
	a1[2] = a0[2];
	tr = SV_Move( a0, bot_duck_min, bot_duck_max, a1, MOVE_NORMAL, me, false );
	return tr.startsolid ? 0 : (int)( tr.fraction * 100.0f );
}

static void Bot_Face( const vec3_t eye, const vec3_t to, int pitch );

/* -rpbotfine: the ten-a-second trace (below), and the jump's reckoning
   with it, for reading a stall frame by frame */
static int bot_fine = -1;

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
		Bot_BreakDone( );
		return 0;
	}
	if( !bot.break_t )
	{
		bot.break_t = now;
		bot.blocked_said = 3;
		Bot_Say( "rp-bot: on %s %s in the way before point %d: breaking it\n", bot.map,
			SV_ClassName( e ), bot.at + 1 );
		/* with the crowbar when the user has it (HL's WEAPON_CROWBAR, bit 1),
		   as a player breaks a grate: no ammo to run out, and a grate
		   marked "crowbar" (spawnflag 256) breaks at one hit. The last
		   weapon picked up is the one held, and it failed: the pistol
		   empty on c1a2's grates (health 70, crowbar ones), grenades held
		   in c1a4i (K13 PC pc15: 14 of 68 still whole) */
		/* out of the crowbar's reach (32 from the eye, HL's crowbar.cpp), the
		   pistol (WEAPON_GLOCK, bit 2), as a player shoots a crate the
		   user can't swing at: c1a4i's crate at a ladder's top, 42 under
		   the eye, and the one in its crawlway, both "still whole" after
		   3 s of swings (K13 PC) */
		vec3_t near;
		float  reach;

		VectorAdd( me->v.origin, me->v.view_ofs, eye );
		for( int i = 0; i < 3; i++ )
			near[i] = Q_min( Q_max( eye[i], e->v.absmin[i] ), e->v.absmax[i] ) - eye[i];
		reach = VectorLength( near );
		if( reach > 28.0f && ( me->v.weapons & ( 1 << 2 )))
		{
			if( Q_stricmp( SV_GetString( me->v.weaponmodel ), "models/p_9mmhandgun.mdl" ))
			{
				Cbuf_AddText( "weapon_9mmhandgun\n" );
				bot.break_crowbar = 1;
			}
		}
		else if(( me->v.weapons & ( 1 << 1 )) && Q_stricmp( SV_GetString( me->v.weaponmodel ), "models/p_crowbar.mdl" ))
		{
			Cbuf_AddText( "weapon_crowbar\n" );
			bot.break_crowbar = 1;
		}
	}
	/* aimed at the part of it nearest the eye along the way, not its
	   middle: a vent's grate is a long brush whose middle is out of a
	   crowbar's 32-unit reach (c1a2's vents: 9 s of swings, whole, then
	   the put-on, K13 PC) */
	VectorAdd( me->v.origin, me->v.view_ofs, eye );
	/* (8 in from its edges across the way, where the box allows: c1a4i's
	   ladder crate, aimed at from under its rim, 1 in, took 3 s of
	   crowbar swings whole; the swing's line passed its edge, K13 PC) */
	for( int i = 0; i < 3; i++ )
	{
		float in = fabsf( dir[i] ) < 0.5f ? Q_min( 8.0f, ( e->v.absmax[i] - e->v.absmin[i] ) * 0.5f ) : 1.0f;

		mid[i] = Q_min( Q_max( eye[i] + dir[i] * 40.0f, e->v.absmin[i] + in ), e->v.absmax[i] - in );
	}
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
	/* weapons, ammo, and what a dead soldier drops (a weaponbox: the gun
	   and its rounds). Ammo, as a player takes it: with only weapons
	   picked up the guns ran dry and the game fell back to the crowbar,
	   243 of pc20's 280 fights begun holding it (K13 PC) */
	if( w->free || dx * dx + dy * dy > 300.0f * 300.0f
		|| ( Q_strncmp( SV_ClassName( w ), "weapon_", 7 ) && Q_strncmp( SV_ClassName( w ), "ammo_", 5 )
		&& Q_strcmp( SV_ClassName( w ), "weaponbox" )))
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

	/* touching it and it's still there: the game didn't give it (ammo
	   the user is full of), so left at once, not after 6 s */
	int touching = bot.grab && !svgame.edicts[bot.grab].free
		&& me->v.absmin[0] <= svgame.edicts[bot.grab].v.absmax[0] && me->v.absmax[0] >= svgame.edicts[bot.grab].v.absmin[0]
		&& me->v.absmin[1] <= svgame.edicts[bot.grab].v.absmax[1] && me->v.absmax[1] >= svgame.edicts[bot.grab].v.absmin[1]
		&& now - bot.grab_since > 0.5;

	if( bot.grab && ( now - bot.grab_since > 6.0 || touching || !Bot_GrabOk( me, feet, &svgame.edicts[bot.grab] )))
	{
		if( now - bot.grab_since > 6.0 || touching )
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

static int Bot_Friendly( const char *c );

/* The user stops where the user stands, as a player taps back against the
   run: the keys pointing against the ground speed from where the user
   faces are held (over 40 a second), else all let go. HL's friction
   alone takes ~0.3 s from a run, 50 units: past a lip, a fall (K13 PC:
   c4a1e's lift shaft, reached at 346 a second, the wait let go of
   forward and the user slid in) */
static void Bot_Brake( edict_t *me )
{
	float vx = me->v.velocity[0], vy = me->v.velocity[1], vs = sqrtf( vx * vx + vy * vy );
	float yaw = DEG2RAD( cl.viewangles[YAW] ), fx = cosf( yaw ), fy = sinf( yaw );
	float df = 0.0f, dr = 0.0f;

	if(( me->v.flags & FL_ONGROUND ) && vs > 40.0f )
	{
		df = -( vx * fx + vy * fy ) / vs;
		dr = -( vx * fy - vy * fx ) / vs;
	}
	Bot_Hold( "forward", &bot.forward, df > 0.3f );
	Bot_Hold( "back", &bot.backing, df < -0.3f );
	Bot_Hold( "moveright", &bot.right, dr > 0.3f );
	Bot_Hold( "moveleft", &bot.left, dr < -0.3f );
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
			/* the route on along the floor (its point not above the user) and a
			   breakable in the way: broken, not climbed, as the runner broke
			   it; c2a5w's crate over point 8 was crouch-jumped, and on top
			   the user stood 48 over the point, never reaching it, put on
			   twice (K13 PC) */
			if( p->z - feet[2] < 18.0f && Bot_BreakAhead( me, dir, now ))
				;
			else if( Bot_Clear( me, me->v.origin, 0.0f, dir, 40.0f, 24.0f ) >= 100 )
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
			/* too high for a plain jump: a crouch jump lifts the feet 63 (up
			   standing, ducked in the air), the ducked hull 36 high; a
			   player hops a waist-high rail or box that way. 29 of pc16's
			   put-ons followed "blocked by worldspawn" with the user on
			   the route's line, under a jump point or 40-60 under the
			   next (K13 PC) */
			else if( Bot_ClearDucked( me, dir, 63.0f, 24.0f ) >= 100 )
			{
				if( now >= bot.pressed_until )
				{
					bot.pressed_until = now + 0.8;
					Cbuf_AddText( "-duck\nwait\nwait\n+jump\nwait\nwait\nwait\n+duck\nwait\n-jump\n" );
					bot.ducking = 1;
					if( bot.blocked_said != 6 )
						Bot_Say( "rp-bot: on %s blocked before point %d: crouch-jumped it\n", bot.map, bot.at + 1 );
					bot.blocked_said = 6;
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
				/* one of the side in the way (a guard, a scientist): a player
				   gives way and lets the user pass, as the map's script
				   wants the user somewhere. c0a0e: Barney's walk to the
				   button for the bars ends where Gordon stood waiting to
				   go on; rounded, put on past the user, and the bars
				   stayed shut (K13 PC). Twice at most a point, then as
				   before */
				if( now >= bot.yield_until && bot.yield_n < 2 )
				{
					vec3_t  y0, y1;
					trace_t ty;

					VectorCopy( me->v.origin, y0 );
					VectorMA( y0, 24.0f, dir, y1 );
					ty = SV_Move( y0, me->v.mins, me->v.maxs, y1, MOVE_NORMAL, me, false );
					if( ty.ent && ( ty.ent->v.flags & FL_MONSTER ) && ty.ent->v.deadflag == DEAD_NO
						&& Bot_Friendly( SV_GetString( ty.ent->v.classname )))
					{
						bot.yield_until = now + 2.0;
						bot.yield_n++;
						Bot_Say( "rp-bot: on %s %s %s in the way before point %d: gave way\n", bot.map,
							SV_GetString( ty.ent->v.classname ), SV_GetString( ty.ent->v.targetname ), bot.at + 1 );
						return;
					}
				}
				/* a hostile the user left after its 8 s, standing in the way: off
				   the left list, fought again, as a player kills what blocks
				   a crawlway (c3a2a's alien grunt in the vent's mouth before
				   point 223, fought, left, then rounded and put on three
				   times, K13 PC) */
				{
					vec3_t  h0, h1;
					trace_t th;

					VectorCopy( me->v.origin, h0 );
					VectorMA( h0, 24.0f, dir, h1 );
					th = SV_Move( h0, me->v.mins, me->v.maxs, h1, MOVE_NORMAL, me, false );
					if( th.ent && th.ent != svgame.edicts && th.ent->v.deadflag == DEAD_NO && th.ent->v.health > 0.0f
						&& th.ent->v.takedamage != DAMAGE_NO && !Bot_Friendly( SV_GetString( th.ent->v.classname )))
					{
						int n = NUM_FOR_EDICT( th.ent ), was = 0;

						for( int k = 0; k < (int)ARRAYSIZE( bot.ignored ); k++ )
							if( bot.ignored[k] == n )
							{
								bot.ignored[k] = 0;
								was = 1;
							}
						if( was )
						{
							Bot_Say( "rp-bot: on %s the %s he left is in his way before point %d: fought again\n", bot.map,
								SV_GetString( th.ent->v.classname ), bot.at + 1 );
							bot.enemy = n;
							bot.enemy_since = now;
							return;
						}
					}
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
		Bot_BreakDone( );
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
	bot.chg_lm[0] = 0;
	/* the one that leads to the route's next map, from the map's own
	   text (c1a0e's route ended short, 1,000 units and more from its
	   trigger: the nearest-only search found none, the console's change
	   loaded c1a0c new and the suit was gone, K13 PC); else the live one
	   nearest the route's last point */
	/* every trigger that leads there, in turn (c1a2b has two to c1a2c: the
	   first in a vent, K13 PC), then the live one nearest the route's last
	   point when the map's text names none */
	/* ...nearest the route's last point first: c1a4b has three doors to
	   c1a4i, and the first in the map's list put the user beside
	   c1a4i's way back, which the user crossed 2 s in; the loop round
	   c1a4's maps began again (K13 PC pc14) */
	int   order[32], no = 0;
	float od[32];

	if( bot.n > 0 )
		VectorSet( last, bot.p[bot.n - 1].x, bot.p[bot.n - 1].y, bot.p[bot.n - 1].z );
	else if( me )
		VectorCopy( me->v.origin, last );
	for( int i = 1; me && i < svgame.numEntities && no < 32; i++ )
	{
		const edict_t *e = &svgame.edicts[i];
		int           k;
		float         d;

		if( e->free || Q_strcmp( SV_GetString( e->v.classname ), "trigger_changelevel" ))
			continue;
		Q_strncpy( model, SV_GetString( e->v.model ), sizeof( model ));
		if( !Bot_LeadsTo( model, bot.to, lm, sizeof( lm )))
			continue;
		VectorAverage( e->v.absmin, e->v.absmax, c );
		d = VectorDistance( c, last );
		for( k = no; k > 0 && od[k - 1] > d; k-- )
		{
			order[k] = order[k - 1];
			od[k] = od[k - 1];
		}
		order[k] = i;
		od[k] = d;
		no++;
	}
	for( int pass = 0; me && pass < 2; pass++ )
	{
		for( int j = pass == 0 ? 0 : 1; j < ( pass == 0 ? no : svgame.numEntities ); j++ )
		{
			int           i = pass == 0 ? order[j] : j;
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
			/* ...and one that only a use sets off (spawnflag 2, "USE Only":
			   c2a4e's lm4 to c2a4f, a floor sheet the map fires; stood in
			   it, nothing, and the console's change after 3 s took the suit
			   and every weapon, K13 PC pc20) */
			if( SV_GetString( e->v.targetname )[0] || ( e->v.spawnflags & 2 ))
			{
				/* (no transition volume: inside the trigger's own box, where the
				   map has the user when it fires it, so the landmark
				   carries the user over to the right place; c2a4e's lm4
				   to c2a4f, a floor sheet the user was 377 from, K13 PC
				   pc23) */
				int has_vol = Bot_TransitionBox( lm, vmn, vmx );

				if( !has_vol )
				{
					VectorCopy( e->v.absmin, vmn );
					VectorCopy( e->v.absmax, vmx );
				}
				if( !( me->v.absmin[0] <= vmx[0] && me->v.absmax[0] >= vmn[0] && me->v.absmin[1] <= vmx[1]
					&& me->v.absmax[1] >= vmn[1] && me->v.absmin[2] <= vmx[2] && me->v.absmax[2] >= vmn[2] )
					&& Bot_StandIn( vmn, vmx, at, &dk ))
				{
					Bot_Say( "rp-bot: on %s put inside the %s %s at (%.0f %.0f %.0f)\n", bot.map,
						has_vol ? "transition volume" : "level change's box, landmark", lm, at[0], at[1], at[2] );
					bot.moved_t = sv.time;
					Cbuf_AddText( va( "rp_setpos %.0f %.0f %.0f 0 %.0f %d\n", at[0], at[1], at[2], cl.viewangles[YAW], dk ));
				}
				Q_strncpy( bot.chg_lm, lm, sizeof( bot.chg_lm ));
				Bot_Say( "rp-bot: on %s fired the level change to %s (%s)\n", bot.map, bot.to,
					SV_GetString( e->v.targetname )[0] ? SV_GetString( e->v.targetname ) : "use only" );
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
				Q_strncpy( bot.chg_lm, lm, sizeof( bot.chg_lm ));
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
static int bot_land_mover; // Bot_LandingThere's last call: a moving brush near the landing

static int Bot_LandingThere( edict_t *me, const botpoint_t *p, float t )
{
	vec3_t  a, b, lo = { -8.0f, -8.0f, 0.0f }, hi = { 8.0f, 8.0f, 8.0f };
	trace_t tr;
	int     near = 0;

	bot_land_mover = 0;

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
		near = bot_land_mover = 1;
		VectorMA( e->v.absmin, t, e->v.velocity, mn );
		VectorMA( e->v.absmax, t, e->v.velocity, mx );
		if( p->x > mn[0] + 8.0f && p->x < mx[0] - 8.0f && p->y > mn[1] + 8.0f && p->y < mx[1] - 8.0f
			&& p->z > mx[2] - 80.0f && p->z < mx[2] + 24.0f )
			return 1;
	}
	if( near )
		return 0;

	/* a ladder caught in the air is a landing too: c1a2b's shaft, the
	   runner's jump onto its last ladder (point 80), waited for 30 s as
	   "not there" and then leapt at blind, fallen 400 (K13 PC) */
	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];

		if( e->free || Q_strcmp( SV_GetString( e->v.classname ), "func_ladder" ))
			continue;
		if( p->x > e->v.absmin[0] - 32.0f && p->x < e->v.absmax[0] + 32.0f && p->y > e->v.absmin[1] - 32.0f
			&& p->y < e->v.absmax[1] + 32.0f && p->z > e->v.absmin[2] - 48.0f && p->z < e->v.absmax[2] + 8.0f )
			return 1;
	}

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

/* No floor under the hull 24 units on toward `to` (42 down): the user
   stands at a lip */
static int Bot_AtLip( edict_t *me, const vec3_t feet, const vec3_t to )
{
	float   lx = to[0] - feet[0], ly = to[1] - feet[1], ld = sqrtf( lx * lx + ly * ly );
	vec3_t  a0, a1;
	trace_t tr;

	if( ld < 1.0f )
		return 0;
	a0[0] = me->v.origin[0] + 24.0f * lx / ld;
	a0[1] = me->v.origin[1] + 24.0f * ly / ld;
	a0[2] = me->v.origin[2] + 2.0f;
	VectorCopy( a0, a1 );
	a1[2] -= 42.0f;
	tr = SV_Move( a0, me->v.mins, me->v.maxs, a1, MOVE_NOMONSTERS, me, false );
	return !tr.startsolid && tr.fraction >= 1.0f;
}

/* A climb's way onto its ladder: on the ground, the nearest place of the
   nearest func_ladder that runs up toward the point (its box within 96
   units of the point across, reaching from the feet to the point's
   height), for the user to walk into, as a player does before climbing
   (K13, PC from c2a1: c2a1b's shaft ladders, the climb's point straight
   over the shaft's middle and the ladder on its wall; the user stood
   under the point 10 s, twice, never touching the ladder). 1 and `at`
   set, else 0. */
static int Bot_LadderFoot( const botpoint_t *p, const vec3_t feet, vec3_t at, int mid )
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
			/* the nearest place of it, the point's height; or its middle,
			   for one the user falls onto (from its edge the fall's
			   drift takes the user past it) */
			at[0] = mid ? 0.5f * ( e->v.absmin[0] + e->v.absmax[0] ) : Q_max( e->v.absmin[0], Q_min( feet[0], e->v.absmax[0] ));
			at[1] = mid ? 0.5f * ( e->v.absmin[1] + e->v.absmax[1] ) : Q_max( e->v.absmin[1], Q_min( feet[1], e->v.absmax[1] ));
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
	/* not a ride: what turns or carries in place (a fan, a crusher's wheel,
	   a belt, a swinging thing) takes the user nowhere; c2a4e's
	   machinery had the user wait 240 s a dozen times, the map's 2,700 s
	   gone (K13 PC pc15) */
	{
		const char *cls = SV_GetString( g->v.classname );

		if( !Q_strcmp( cls, "func_rotating" ) || !Q_strcmp( cls, "func_conveyor" )
			|| !Q_strcmp( cls, "func_pendulum" ) || g == svgame.edicts )
			return 0;
	}
	if( VectorLength( g->v.velocity ) > 1.0f || VectorLength( g->v.avelocity ) > 1.0f )
	{
		bot.ride_still_t = 0.0;
		return 2; // under way
	}
	if( !(( g->v.spawnflags & 2 ) && !Q_strcmp( SV_GetString( g->v.classname ), "func_tracktrain" )))
		return 0;
	/* ...but one still for 30 s has reached its stop: a player gets off
	   (c0a0e: the tram's end, the door open; the user waited 240 s in it
	   and was put out through its wall, every run, K13 PC). The intro's
	   stops along the way are a few seconds */
	if( bot.ride_still_g != NUM_FOR_EDICT( g ) || !bot.ride_still_t || sv.time < bot.ride_still_t )
	{
		bot.ride_still_g = NUM_FOR_EDICT( g );
		bot.ride_still_t = sv.time;
	}
	if( sv.time - bot.ride_still_t > 30.0 )
	{
		if( !bot.ride_still_said )
		{
			Bot_Say( "rp-bot: on %s the %s %s has stood 30 s: off it\n", bot.map, SV_GetString( g->v.classname ),
				SV_GetString( g->v.targetname ));
			/* on from the nearest point of the next 12, as the user stands
			   now (c0a0e's first five points were taped 230 over the
			   tram's floor: kept on point 1, the user was put up there) */
			if( bot.have )
				Bot_Rejoin( me, bot.at + 1, Q_min( bot.at + 13, bot.n ), "off the train" );
		}
		bot.ride_still_said = 1;
		return 0;
	}
	bot.ride_still_said = 0;
	return 1;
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
		/* (mines are walked round, never shot: c2a5d's, among warheads,
		   end the game when one goes off) */
		"monster_tripmine", "monster_satchel",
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

		/* (a monster_ by name too: the barnacle never sets FL_MONSTER (hlsdk
		   barnacle.cpp), so it was never fought; c1a3a's held the user
		   at the ceiling till put on 441 units, every run, K13 PC) */
		if( e->free || ( !( e->v.flags & FL_MONSTER ) && Q_strncmp( SV_ClassName( e ), "monster_", 8 ))
			|| e->v.deadflag != DEAD_NO || e->v.health <= 0.0f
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

/* every hit box of a boss as it stands, one line each: its group, its
   middle, its three half lengths and their ways (what covers what is then
   worked out from a log, off line) */
static void Bot_SayBoxes( edict_t *e, const vec3_t eye )
{
	model_t       *mod = SV_ModelHandle( e->v.modelindex );
	studiohdr_t   *h;
	mstudiobbox_t *bb;
	hull_t        *hull;
	vec3_t        size = { 0.0f, 0.0f, 0.0f };
	int           n = 0;

	if( !mod || mod->type != mod_studio || !( h = (studiohdr_t *)Mod_StudioExtradata( mod )))
		return;
	hull = Mod_HullForStudio( mod, e->v.frame, e->v.sequence, e->v.angles, e->v.origin, size, e->v.controller,
		e->v.blending, &n, e );
	if( !hull || n <= 0 || n > h->numhitboxes )
		return;
	bb = (mstudiobbox_t *)((byte *)h + h->hitboxindex );
	Bot_Say( "rp-boxes: from (%.0f %.0f %.0f), it at (%.0f %.0f %.0f), sequence %d, frame %.0f\n", eye[0], eye[1], eye[2],
		e->v.origin[0], e->v.origin[1], e->v.origin[2], e->v.sequence, e->v.frame );
	for( int i = 0; i < n; i++ )
	{
		const mplane_t *pl = hull[i].planes;
		vec3_t         m;

		VectorClear( m );
		for( int k = 0; k < 3; k++ )
			VectorMA( m, 0.5f * ( pl[2 * k].dist + pl[2 * k + 1].dist ), pl[2 * k].normal, m );
		Bot_Say( "rp-box: %d group %d mid %.0f %.0f %.0f half %.0f %.0f %.0f ways %.2f %.2f %.2f %.2f %.2f %.2f %.2f %.2f %.2f\n", i, bb[i].group,
			m[0], m[1], m[2], 0.5f * fabsf( pl[0].dist - pl[1].dist ), 0.5f * fabsf( pl[2].dist - pl[3].dist ), 0.5f * fabsf( pl[4].dist - pl[5].dist ),
			pl[0].normal[0], pl[0].normal[1], pl[0].normal[2], pl[2].normal[0], pl[2].normal[1], pl[2].normal[2], pl[4].normal[0], pl[4].normal[1], pl[4].normal[2] );
	}
}

/* a place in any hit box of `group` that a shot from `eye` meets first,
   in `out`; 0 when all of them are covered. The Nihilanth's brain is three
   boxes in a ring of petals: shut, no line from beside it meets them, and
   from over it one in four does. 216 places a box, 60 looked at a call, on
   from where the last call stopped, the last good one first */
static int Bot_HitsGroup( edict_t *me, const vec3_t eye, const vec3_t aim, edict_t *b, int group );

static int Bot_OpenTo( edict_t *me, const vec3_t eye, edict_t *b, int group, vec3_t out )
{
	static int    at, good = -1;
	model_t       *mod = SV_ModelHandle( b->v.modelindex );
	studiohdr_t   *h;
	mstudiobbox_t *bb;
	hull_t        *hull;
	vec3_t        size = { 0.0f, 0.0f, 0.0f }, mid[4], way[4][3];
	int           n = 0, m = 0;

	if( !mod || mod->type != mod_studio || !( h = (studiohdr_t *)Mod_StudioExtradata( mod )))
		return 0;
	hull = Mod_HullForStudio( mod, b->v.frame, b->v.sequence, b->v.angles, b->v.origin, size, b->v.controller,
		b->v.blending, &n, b );
	if( !hull || n <= 0 || n > h->numhitboxes )
		return 0;
	bb = (mstudiobbox_t *)((byte *)h + h->hitboxindex );
	for( int i = 0; i < n && m < 4; i++ )
	{
		const mplane_t *pl = hull[i].planes;

		if( bb[i].group != group )
			continue;
		VectorClear( mid[m] );
		for( int k = 0; k < 3; k++ )
		{
			VectorMA( mid[m], 0.5f * ( pl[2 * k].dist + pl[2 * k + 1].dist ), pl[2 * k].normal, mid[m] );
			VectorScale( pl[2 * k].normal, 0.5f * fabsf( pl[2 * k].dist - pl[2 * k + 1].dist ), way[m][k] );
		}
		m++;
	}
	if( !m )
		return 0;
	for( int t = -1; t < 60; t++ )
	{
		int    q = t < 0 ? good : at++ % ( m * 216 );
		vec3_t p;

		if( q < 0 || q >= m * 216 )
			continue;
		VectorCopy( mid[q % m], p );
		VectorMA( p, ( q / m % 6 - 2.5f ) * 0.36f, way[q % m][0], p );
		VectorMA( p, ( q / m / 6 % 6 - 2.5f ) * 0.36f, way[q % m][1], p );
		VectorMA( p, ( q / m / 36 - 2.5f ) * 0.36f, way[q % m][2], p );
		if( Bot_HitsGroup( me, eye, p, b, group ))
		{
			good = q;
			VectorCopy( p, out );
			return 1;
		}
	}
	good = -1;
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
static int Ghost_HasBoss( void );

static int Bot_Boss( edict_t *me, double now )
{
	edict_t   *b;
	vec3_t    eye, aim, lo, hi;
	int       t;
	float     dist;

	if( !bot.short_route )
		return 0;
	/* (the track says where she is fought: Ghost_Boss's. Both at it,
	   c4a2a's was taken from a doorway she never came to, K13 PC) */
	if( Ghost_HasBoss( ))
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

/* ---- the runner's own play (K13, 2026-12-24: a run that
   needs hundreds of saves is no measure of how a person plays) ----

   What others do: movement servers' replay bots (KZ, bhop) play a
   recorded human run on a bot frame by frame and teleport it back when it
   drifts; Half-Life's TAS tools (bxt-rs) replay inputs open loop and say
   long runs desync; Valve's timedemo replays a demo, its view only. Ours:
   the speedrun's own demo, every frame of it (250 a second: where the
   runner was, how fast, where the user looked, the buttons), is a track
   Gordon is steered along with the loop closed: each frame the runner's
   frame nearest the user is found, and the user is given the move that
   puts the user on the runner's place a moment ahead, looking where the
   runner looked, with the runner's jumps, ducks, uses and shots at the
   places the user made them. A drift is steered out, never allowed to add
   up, so no teleport is the method; the bot's route only takes over where
   the world differs from the runner's (a door not yet open, a monster in
   the way), and hands back when the user is on the track again.

   The tracks: `-rpghost <folder>` holds <map>.rpg, each map's visits
   in the run (made from the demos by docs/research/hl-taped-run.md's
   converter; the PC's recording only, never the X51v, which replays the
   tape: so read whole, a few MB a map on the PC, ADR-0039's limit is the
   X51v's) */
typedef struct
{
	float t;        // seconds from the track's start
	float org[3], vel[3], ang[3];
	uint16_t btn;
	byte  ground;
	byte  soft; // a place between two points of a player-made route: its height a guess
	byte  must; // 1: a place of the story (the suit, a trigger), never cut past; 2: a button, pressed till it takes; 3: a lift, ridden to this place; 4: a person asked along, then waited for; 5: a train, boarded and driven to this place; 6: a wheel, held turning till its door is open; 7: over a gap to this place by a platform passing under it
	float vz;
} ghostf_t;

static struct
{
	ghostf_t *f;    // every track of the map, one after another
	int      n;
	int      start[16], len[16], tracks;
	int      tr;    // the track followed (-1 none)
	int      at;    // the runner's frame nearest the user, last look
	int      fired; // the last frame whose button presses were given
	int      on;    // steering this frame (the move to give)
	double   off_until, best_t, wait_t, clock_t;
	float    rt;    // the runner's clock while Gordon is where the runner was
	int      best_at, said, reacquire;
	int      back, retry_j, retries; // a missed jump tried again: the runner's frame gone back to, the jump, tries
	double   back_t;
	int      gave_at; // the runner's frame given up at: re-taken only past it
	int      gives;   // given up again at about the same place
	int      passed;  // places of the story up to this frame are done with
	double   use_t, use_next; // at a button since; the next press
	float    use_state;
	int      use_e;   // that button's edict
	double   ride_t;  // at a lift of the story since
	int      ride_i;  // its frame
	double   held_t;  // up on a barnacle's tongue since
	int      lead_e;  // who the user leads, an edict
	int      lead_n;  // times asked
	int      lead_s;  // 0 waits to ask, 1 asked: off to see if the user comes, 2 back to ask again
	double   lead_t;  // this step's start
	double   lead_h;  // stood for the user to catch up since
	vec3_t   lead_o;  // where the user stood when asked
	int      shut_i;  // the runner's frame a door or a pane stopped the user at
	double   shut_t;
	double   load_t;  // the map begun
	double   cart_t;  // the test chamber's cart up on its lift since
	double   done_t; // at the track's end, where the game itself changes the level: since when
	double   hold_until, mon_t; // giving way to a monster: standing back till; blocked by one since
	char     map[32];
	usercmd_t cmd;
} ghost = { .tr = -1, .back = -1, .retry_j = -1 };

static void Ghost_Load( const char *map )
{
	char    dir[256], path[512];
	FILE    *fp;
	uint32_t ntr = 0;

	free( ghost.f );
	ghost.f = NULL;
	ghost.n = ghost.tracks = 0;
	ghost.tr = -1;
	ghost.on = 0;
	Q_strncpy( ghost.map, map, sizeof( ghost.map ));
	if( !Sys_GetParmFromCmdLine( "-rpghost", dir ) || !dir[0] )
		return;
	Q_snprintf( path, sizeof( path ), "%s/%s.rpg", dir, map );
	fp = fopen( path, "rb" );
	if( !fp )
	{
		Bot_Say( "rp-bot: %s has no runner's track: the route alone\n", map );
		return;
	}
	if( fread( path, 1, 4, fp ) == 4 && !memcmp( path, "RPG2", 4 ) && fread( &ntr, 4, 1, fp ) == 1 && ntr && ntr <= 16 )
	{
		long here = ftell( fp ), total = 0;
		uint32_t k, c;

		for( k = 0; k < ntr; k++ )
		{
			if( fread( &c, 4, 1, fp ) != 1 || c > 200000 )
				break;
			total += c;
			fseek( fp, (long)c * 48, SEEK_CUR );
		}
		if( k == ntr && ( ghost.f = calloc( total, sizeof( ghostf_t ))))
		{
			fseek( fp, here, SEEK_SET );
			for( k = 0; k < ntr; k++ )
			{
				float acc = 0.0f;

				if( fread( &c, 4, 1, fp ) != 1 )
					break;
				ghost.start[k] = ghost.n;
				ghost.len[k] = (int)c;
				for( uint32_t i = 0; i < c; i++ )
				{
					byte     r[48];
					ghostf_t *g = &ghost.f[ghost.n++];
					float    dt;

					if( fread( r, 1, 48, fp ) != 48 )
						break;
					memcpy( &dt, r, 4 );
					acc += dt > 0.0f && dt < 0.1f ? dt : 0.0f;
					g->t = acc;
					memcpy( g->org, r + 4, 12 );
					memcpy( g->vel, r + 16, 12 );
					memcpy( g->ang, r + 28, 12 );
					memcpy( &g->btn, r + 40, 2 );
					g->ground = r[42];
					g->soft = r[43] & 1;
					g->must = r[43] >> 1;
					memcpy( &g->vz, r + 44, 4 );
				}
			}
			ghost.tracks = (int)k;
		}
	}
	fclose( fp );
	Bot_Say( "rp-bot: %s: the runner's track, %d visit%s, %d frames\n", map, ghost.tracks, ghost.tracks == 1 ? "" : "s", ghost.n );
}

/* Gordon's feet below the origin (the hull's bottom: -36 standing, -18
   ducked), set each bot frame */
static float ghost_foot = -36.0f;
static int   ghost_use;

/* the runner's feet against Gordon's, never their hull centres: standing
   up moves a centre 18, more than the 16 the runner's clock allows, so a
   runner who stood up from a crawl was never caught up with (c1a0b's
   frame 1,856, K13 PC, the 2026-12-24 stall list) */
/* (between two points of a player-made route the height is a guess: a
   ledge's edge, a step. So it counts a quarter there, up to a jump and
   more either way: held to it, Gordon stood over places inside the floor,
   c1a0d's suit room, c1a1c's shaft, K13 PC) */
static float Ghost_Dz( const ghostf_t *g, float dz )
{
	/* (dz is the place's height over the feet: up, no more than a jump; 74
	   up was the floor over the water the user swam in, taken for the
	   own, c1a1b, K13 PC) */
	return g->soft && dz < 46.0f && dz > -100.0f ? dz * 0.25f : dz;
}

static float Ghost_D2( const ghostf_t *g, const vec3_t o )
{
	float gf = g->vz < 20.0f ? -18.0f : -36.0f;
	float dx = g->org[0] - o[0], dy = g->org[1] - o[1], dz = Ghost_Dz( g, ( g->org[2] + gf ) - ( o[2] + ghost_foot ));
	return dx * dx + dy * dy + dz * dz;
}

/* the runner's frame nearest the user: from 0.5 s behind the last look to 3
   s ahead of it (never across the track to where the runner came back by
   later); with no track yet, the nearest of all within 256, the earliest */
/* the farthest frame the user may be at, from frame i: the next place of
   the story not yet stood at. Without it the way out of a side room,
   back past its door, was "further along" than the room, and Gordon
   cut the HEV suit, the motor's button and with it the cart (c1a0d,
   c1a0e, K13 PC) */
static int Ghost_Lim( const vec3_t o, int i )
{
	int end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1;

	if( i <= ghost.passed )
		i = ghost.passed + 1;
	for( ; i < end; i++ )
		if( ghost.f[i].must && !( i <= ghost.at + 1 && ghost.f[i].must == 1 && Ghost_D2( &ghost.f[i], o ) < 28.0f * 28.0f ))
			return i;
	return end;
}

/* when something in the way was last being broken or fought: no other way
   is looked for meanwhile (c3a2e's crates left half broken) */
static double ghost_break_t;

static int Ghost_Near( const vec3_t o, float *d2 )
{
	int   best = -1, a, b, lim;
	float bd = 1e30f;

	/* a visit that begins where the user came in is the one played: c2a1b's
	   first visit ends where its second begins, and the user was walked
	   back out the door the user came by, a loop */
	if( ghost.tr < 0 && ghost.tracks > 1 )
	{
		float sd = 450.0f * 450.0f; // (looked at 0.7 s in, still running on from the door)
		int   s = -1;

		for( int k = 0; k < ghost.tracks; k++ )
		{
			float d = Ghost_D2( &ghost.f[ghost.start[k]], o );

			if( d < sd - 1.0f )
				for( int i = ghost.start[k]; i < ghost.start[k] + ghost.len[k] && ghost.f[i].t - ghost.f[ghost.start[k]].t < 4.0f; i++ )
					if( Ghost_D2( &ghost.f[i], o ) < 300.0f * 300.0f ) // (203 off at c2a2g's second, the user played the first again and was back in c2a2h, K13 PC ev)
					{
						sd = d;
						s = k;
						break;
					}
		}
		if( s >= 0 )
		{
			ghost.tr = s;
			for( int i = ghost.start[s]; i < ghost.start[s] + ghost.len[s] && ghost.f[i].t - ghost.f[ghost.start[s]].t < 3.0f; i++ )
			{
				float d = Ghost_D2( &ghost.f[i], o );

				if( d < bd - 1.0f )
				{
					bd = d;
					best = i;
				}
			}
			*d2 = bd;
			return best;
		}
	}
	if( ghost.tr < 0 )
	{
		for( int k = 0; k < ghost.tracks; k++ )
			for( int i = ghost.start[k]; i < ghost.start[k] + ghost.len[k]; i++ )
			{
				float d = Ghost_D2( &ghost.f[i], o );
				if( d < bd - 1.0f )
				{
					bd = d;
					best = i;
				}
			}
		/* the earliest frame about as near (within 32 more): a runner
		   passes the start again later (c4a1e's tower, K13 PC: frame
		   15,145 of 28,365 taken, the map's first half skipped) */
		if( best >= 0 )
		{
			float lim = ( sqrtf( bd ) + 32.0f ) * ( sqrtf( bd ) + 32.0f );

			for( int i = 0; i < ghost.n; i++ )
				if( Ghost_D2( &ghost.f[i], o ) <= lim )
				{
					best = i;
					bd = Ghost_D2( &ghost.f[i], o );
					break;
				}
		}
		if( best >= 0 && bd < 512.0f * 512.0f )
			for( int k = 0; k < ghost.tracks; k++ )
				if( best >= ghost.start[k] && best < ghost.start[k] + ghost.len[k] )
					ghost.tr = k;
		*d2 = bd;
		return bd < 512.0f * 512.0f ? best : -1;
	}
	a = b = ghost.at;
	lim = Ghost_Lim( o, ghost.at );
	/* back from the route (it may have carried the user on past the 3 s
	   window): the rest of the track looked through, the nearest within
	   96 taken */
	if( ghost.reacquire )
	{
		int e = ghost.start[ghost.tr] + ghost.len[ghost.tr];

		ghost.reacquire = 0;
		if( ghost.gave_at + 25 > ghost.at && ghost.gave_at + 25 < e )
		{
			int k = Q_max( ghost.at, ghost.gave_at ), to = ghost.gave_at + 25;

			/* (never over a thing still to do: a grunt held the user 18 frames
			   short of c2a5f's door, and the user was taken up on the
			   way back from it, the door unopened, K13 PC) */
			while( k < to && !( ghost.f[k].must > 1 && k > ghost.passed ))
				k++;
			ghost.at = k;
		}
		/* never more than 10 s of the runner's play ahead: a runner who
		   went round a side room and came back past here is followed
		   round it, never cut off at the return (c1a0d: the HEV suit's
		   room skipped, re-found at the runner's way back, frame 12,275;
		   no suit, so Barney never opened the airlock, K13 PC) */
		{
			int lim = ghost.at;

			int far = Ghost_Lim( o, ghost.at );

			while( lim + 1 < e && lim < far && ghost.f[lim + 1].t - ghost.f[ghost.at].t <= 10.0f )
				lim++;
			e = lim + 1;
		}
		for( int i = ghost.at; i < e; i++ )
		{
			float d = Ghost_D2( &ghost.f[i], o );
			if( d < bd )
			{
				bd = d;
				best = i;
			}
		}
		if( bd < 96.0f * 96.0f )
		{
			/* the earliest about as near (a runner passes a place again
			   later: c1a0d, the hub, re-found at the frame 22,878 of
			   23,570, K13 PC) */
			float lim = ( sqrtf( bd ) + 32.0f ) * ( sqrtf( bd ) + 32.0f );

			for( int i = ghost.at; i < best; i++ )
				if( Ghost_D2( &ghost.f[i], o ) <= lim )
				{
					best = i;
					bd = Ghost_D2( &ghost.f[i], o );
					break;
				}
			*d2 = bd;
			return best;
		}
		bd = 1e30f;
		best = -1;
	}
	while( a > ghost.start[ghost.tr] && ghost.f[ghost.at].t - ghost.f[a - 1].t <= 0.5f )
		a--;
	while( b + 1 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && b < lim && ghost.f[b + 1].t - ghost.f[ghost.at].t <= 3.0f )
		b++;
	/* from the last look on, then back: a tie (the runner standing still)
	   keeps the frame the user is at, never the earliest of the stand,
	   which undid the runner's clock each look (c1a0's start, K13 PC) */
	for( int i = ghost.at; i <= b; i++ )
	{
		float d = Ghost_D2( &ghost.f[i], o );
		if( d < bd )
		{
			bd = d;
			best = i;
		}
	}
	for( int i = ghost.at - 1; i >= a; i-- )
	{
		float d = Ghost_D2( &ghost.f[i], o );
		if( d < bd - 1.0f )
		{
			bd = d;
			best = i;
		}
	}
	*d2 = bd;
	return best;
}

#define g_t( x ) ( ghost.f[x].t )

static int Ghost_At( int i, float ahead )
{
	int   end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1;
	float t = ghost.f[i].t + ahead;

	while( i < end && ghost.f[i + 1].t <= t )
		i++;
	return i;
}

/* the floor the runner stood on at the frame i, there now (a lift, a
   platform that comes and goes) */
static int Ghost_Floor( edict_t *me, const ghostf_t *g )
{
	vec3_t  a, b, lo, hi;
	trace_t tr;
	float   h = g->vz < 20.0f ? 18.0f : 36.0f; // the runner's hull: ducked (eyes 12) or standing (28)

	if( !g->ground )
		return 1;
	VectorSet( lo, -16.0f, -16.0f, -h );
	VectorSet( hi, 16.0f, 16.0f, h );
	VectorCopy( g->org, a );
	VectorCopy( g->org, b );
	b[2] -= 64.0f;
	tr = SV_Move( a, lo, hi, b, MOVE_NOMONSTERS, me, false );
	/* (in something solid where the runner stood: nothing to judge by, never
	   "gone"; K13 PC, c1a4k: the runner ducked under a pipe, judged by
	   Gordon's standing hull, the floor read "gone" and the user waited) */
	return tr.startsolid || tr.allsolid || tr.fraction < 1.0f;
}

/* K13, 2026-12-24: no normal playthrough exists to follow, and a speedrun's
   own keys (its ladder boost, its bunny hops) are not how a player
   plays. Iterate: a player stuck before a ledge, a ladder or a gap tries
   a move and sees where it takes the user; bxt-rs's TAS optimiser does
   the same offline, running the game's own PM code on a copy of the
   player. Ours: where Gordon makes no way along the runner's path, the
   moves a normal player has (run, jump, crouch-jump, crawl, a climb
   looking up or down, each in a spread of directions, then straight on)
   are each run in the game's own player physics (the game library's
   PM_Move, the physents of the last real move, runfuncs off and sounds
   off: no side effect), and the one that takes the user furthest along
   the runner's path is made. The runner's path says where a player goes;
   how the user gets there is a normal player's move found in the real
   physics, never the runner's trick, so the run measures how a person
   plays. PC only: the X51v replays the tape this makes */
#define PLAN_MAX 48 // steps of a plan: 1.5 s at the tape's 1/32 s
#define PLAN_LONG 128 // and of a leap: 4 s, Xen's long falls
static int   ghost_msec = 31;
static int   plan_land; // a leap's run: only a landing counts, however fast
static float plan_tol = 20.0f;
static struct
{
	usercmd_t cmd[PLAN_LONG];
	int       n, at;    // steps, the next one to give
	int       goal;     // the runner's frame it reaches
	double    t;        // when planned
	double    next_t;   // no plan looked for before this (none found)
} plan;

static void Plan_NoSound( int channel, const char *sample, float volume, float attenuation, int fFlags, int pitch )
{
	(void)channel; (void)sample; (void)volume; (void)attenuation; (void)fFlags; (void)pitch;
}

/* (the game's random numbers never drawn from: a replay draws none here,
   and would part from the recording) */
static int Plan_NoRandom( int lo, int hi )
{
	(void)hi;
	return lo;
}

/* one plan run in the player physics from where the user is now: the
   furthest runner's frame (from i to lim) the feet came within 20 of,
   and the step it was first reached at; -1 if the user fell to harm
   or died */
/* The tripmines' beams round the user, looked up again every half second: a
   move that touches one is no way on. c2a5d is a maze of them, each beam
   wired to a warhead: one touched and the game reloads the map (K13 PC) */
#define PLAN_BEAMS 16
static struct { vec3_t a, b; } plan_beam[PLAN_BEAMS];
static int plan_beams;

static void Plan_Beams( edict_t *me )
{
	static double t;

	if( sv.time - t < 0.5 && sv.time >= t )
		return;
	t = sv.time;
	plan_beams = 0;
	for( int j = 1; j < svgame.numEntities && plan_beams < PLAN_BEAMS; j++ )
	{
		edict_t *e = &svgame.edicts[j];
		vec3_t   f, z;
		trace_t  tr;

		if( e->free || Q_strcmp( SV_ClassName( e ), "monster_tripmine" ) || VectorDistance( e->v.origin, me->v.origin ) > 1500.0f )
			continue;
		AngleVectors( e->v.angles, f, NULL, NULL );
		VectorMA( e->v.origin, 2048.0f, f, z );
		tr = SV_Move( e->v.origin, vec3_origin, vec3_origin, z, MOVE_NOMONSTERS, e, false );
		VectorCopy( e->v.origin, plan_beam[plan_beams].a );
		VectorCopy( tr.endpos, plan_beam[plan_beams].b );
		plan_beams++;
	}
}

/* whether a hull at `o`, feet `foot` below it and `top` above, touches one
   (4 units of room kept) */
static int Plan_InBeam( const vec3_t o, float foot, float top )
{
	for( int k = 0; k < plan_beams; k++ )
	{
		float t0 = 0.0f, t1 = 1.0f;
		int   x;

		for( x = 0; x < 3; x++ )
		{
			float a = plan_beam[k].a[x], d = plan_beam[k].b[x] - a, lo, hi, p, q;

			lo = o[x] - ( x == 2 ? foot : 16.0f ) - 4.0f;
			hi = o[x] + ( x == 2 ? top : 16.0f ) + 4.0f;
			if( fabsf( d ) < 0.01f )
			{
				if( a < lo || a > hi )
					break;
				continue;
			}
			p = ( lo - a ) / d;
			q = ( hi - a ) / d;
			t0 = Q_max( t0, Q_min( p, q ));
			t1 = Q_min( t1, Q_max( p, q ));
			if( t0 > t1 )
				break;
		}
		if( x == 3 )
			return 1;
	}
	return 0;
}

/* a leap's press, in steps (-1: not a leap). The first floor the user
   comes down on is the landing or the leap is none: found by walking
   back from a miss, one flew c4a1b's gap 260 past its ledge (K13 PC) */
static int    plan_press = -1;
static vec3_t plan_end;

/* a leap found is a sure one when it lands too with the look 2 degrees to
   either side: c3a2c's core, a leap that held only by grazing a pillar,
   8 off in the running of it, and past the core (K13 PC) */
static int Plan_Sim( edict_t *me, const usercmd_t *cmds, int n, int i, int lim, int *at_step, float *end_d2 );
static int Plan_Sure( edict_t *me, const usercmd_t *cmds, int n, int l )
{
	usercmd_t c[PLAN_LONG];
	float     was = plan_tol, d2;
	int       ok = 1, st;

	plan_tol += 8.0f;
	for( int side = -1; side <= 1 && ok; side += 2 )
	{
		memcpy( c, cmds, sizeof( c[0] ) * n );
		for( int s = 0; s < n; s++ )
			c[s].viewangles[1] += side * 2.0f;
		ok = Plan_Sim( me, c, n, l - 1, l, &st, &d2 ) == l;
	}
	plan_tol = was;
	return ok;
}
static int plan_trace; // the way a leap goes, said step by step
static float plan_speed = 320.0f; // the run-up's
static int plan_grazing; // the leaps that aren't sure taken too

static int Plan_Sim( edict_t *me, const usercmd_t *cmds, int n, int i, int lim, int *at_step, float *end_d2 )
{
	static playermove_t *save; // ~300 KB: taken at the first plan, so never on the X51v
	playermove_t *pm = svgame.pmove;
	int best = i, oldbuttons = me->v.oldbuttons;
	float t = (float)( sv.time * 1000.0 );

	*at_step = 0;
	*end_d2 = 1e30f;
	Plan_Beams( me );
	if( !save && !( save = malloc( sizeof( *save ))))
		return -1;
	*save = *pm;
	VectorCopy( me->v.v_angle, pm->angles );
	VectorCopy( me->v.origin, pm->origin );
	VectorCopy( me->v.velocity, pm->velocity );
	VectorCopy( me->v.basevelocity, pm->basevelocity );
	VectorCopy( me->v.view_ofs, pm->view_ofs );
	VectorCopy( me->v.movedir, pm->movedir );
	VectorCopy( me->v.punchangle, pm->punchangle );
	pm->flDuckTime = me->v.flDuckTime;
	pm->bInDuck = me->v.bInDuck;
	pm->usehull = ( me->v.flags & FL_DUCKING ) ? 1 : 0;
	pm->flTimeStepSound = me->v.flTimeStepSound;
	pm->iStepLeft = me->v.iStepLeft;
	pm->flFallVelocity = me->v.flFallVelocity;
	pm->flSwimTime = me->v.flSwimTime;
	pm->flags = me->v.flags;
	pm->gravity = me->v.gravity;
	pm->friction = me->v.friction;
	pm->waterjumptime = me->v.teleport_time;
	pm->dead = false;
	pm->movetype = me->v.movetype;
	pm->waterlevel = me->v.waterlevel;
	pm->watertype = me->v.watertype;
	pm->clientmaxspeed = me->v.maxspeed;
	pm->PM_PlaySound = Plan_NoSound;
	pm->RandomLong = Plan_NoRandom;
	for( int s = 0; s < n; s++ )
	{
		float fall;

		pm->cmd = cmds[s];
		pm->frametime = cmds[s].msec / 1000.0f;
		pm->time = t;
		t += cmds[s].msec;
		pm->oldbuttons = oldbuttons;
		VectorCopy( pm->angles, pm->oldangles );
		VectorCopy( cmds[s].viewangles, pm->angles );
		pm->runfuncs = false;
		fall = pm->flFallVelocity;
		svgame.dllFuncs.pfnPM_Move( pm, true );
		oldbuttons = cmds[s].buttons;
		/* a floor that turns carries the user round as the user runs on it
		   (c3a2c's core: 120 a second to the side, and each leap
		   planned 45 off its line, K13 PC) */
		if( pm->onground > 0 && pm->onground < pm->numphysent && pm->physents[pm->onground].info > 0 && pm->physents[pm->onground].info < svgame.numEntities )
		{
			edict_t *b = &svgame.edicts[pm->physents[pm->onground].info];

			if( !b->free && fabsf( b->v.avelocity[1] ) > 0.5f )
			{
				float a = DEG2RAD( b->v.avelocity[1] * pm->frametime ), ca = cosf( a ), sa = sinf( a );
				float rx = pm->origin[0] - b->v.origin[0], ry = pm->origin[1] - b->v.origin[1];

				pm->origin[0] = b->v.origin[0] + rx * ca - ry * sa;
				pm->origin[1] = b->v.origin[1] + rx * sa + ry * ca;
			}
		}
		if( plan_trace && s % 3 == 0 )
			Bot_Say( "rp-bot: plan step %d at (%.0f %.0f %.0f) v (%.0f %.0f %.0f) %s%s\n", s, pm->origin[0], pm->origin[1], pm->origin[2],
				pm->velocity[0], pm->velocity[1], pm->velocity[2], pm->onground != -1 ? "ground" : "air", pm->usehull == 1 ? " ducked" : "" );
		/* a landing that hurts (PLAYER_MAX_SAFE_FALL_SPEED, 580): never a
		   normal player's way */
		if( pm->onground != -1 && fall > 580.0f && !plan_land )
		{
			best = -1;
			break;
		}
		if( plan_beams && Plan_InBeam( pm->origin, pm->usehull == 1 ? 18.0f : 36.0f, pm->usehull == 1 ? 18.0f : 36.0f ))
		{
			best = -1;
			break;
		}
		{
			float foot = pm->usehull == 1 ? -18.0f : -36.0f;
			for( int j = best + 1; j <= lim && !( plan_land && pm->onground == -1 ); j++ )
			{
				const ghostf_t *g = &ghost.f[j];
				float dx = g->org[0] - pm->origin[0], dy = g->org[1] - pm->origin[1];
				float dz = ( g->org[2] + ( g->vz < 20.0f ? -18.0f : -36.0f )) - ( pm->origin[2] + foot );

				/* (a leap up onto something: more than a step short of its
				   height is not there, guessed height or not. Down again on
				   the floor under c2a2g's window, 40 too low, was taken for
				   landed in it, K13 PC wb) */
				if( !plan_land || dz <= 19.0f )
					dz = Ghost_Dz( g, dz );
				if( dx * dx + dy * dy + dz * dz < plan_tol * plan_tol )
				{
					best = j;
					*at_step = s;
				}
			}
			if( best >= i )
			{
				const ghostf_t *g = &ghost.f[best < lim ? best + 1 : lim];
				float dx = g->org[0] - pm->origin[0], dy = g->org[1] - pm->origin[1], dz = g->org[2] - pm->origin[2];
				*end_d2 = dx * dx + dy * dy + dz * dz;
			}
		}
		if( plan_press >= 0 )
		{
			if( best == lim )
				break;
			if( s > plan_press + 3 && pm->onground != -1 )
			{
				best = -1;
				break;
			}
		}
	}
	VectorCopy( pm->origin, plan_end );
	*pm = *save;
	return best;
}

/* the runner's jump at frame j, needless: running straight at where the
   user landed gets there too, in the player physics (the bunny hops:
   faster than a player's run, and not how one plays). 0 where the user
   leapt a gap, up a ledge or over something */
static int Plan_HopNeedless( edict_t *me, int j )
{
	int   end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, l = j + 1, st, n, r;
	usercmd_t cmds[PLAN_MAX];
	float d2, dx, dy, yaw;

	if( !( me->v.flags & FL_ONGROUND ) || me->v.waterlevel >= 2 )
		return 0;
	while( l < end && ghost.f[l].ground && ghost.f[l].t - ghost.f[j].t < 0.15f )
		l++; // the press comes a frame or more before the user leaves the floor
	while( l < end && !ghost.f[l].ground && ghost.f[l].t - ghost.f[j].t < 1.2f )
		l++;
	if( !ghost.f[l].ground )
		return 0;
	/* (longer in the air than a hop on the level: a leap down or into a
	   thing that throws, which running doesn't take. c2a4's pipe) */
	if( ghost.f[l].t - ghost.f[j].t > 2.0f * 268.0f / Q_max( svgame.movevars.gravity * ( me->v.gravity > 0.0f ? me->v.gravity : 1.0f ), 100.0f ) + 0.15f )
		return 0;
	dx = ghost.f[l].org[0] - me->v.origin[0];
	dy = ghost.f[l].org[1] - me->v.origin[1];
	if( dx * dx + dy * dy < 32.0f * 32.0f )
		return 0; // a jump up where the user stood
	yaw = RAD2DEG( atan2f( dy, dx ));
	n = (int)(( sqrtf( dx * dx + dy * dy ) / 280.0f + 0.3f ) * 1000.0f / ghost_msec );
	n = n > PLAN_MAX ? PLAN_MAX : n;
	memset( cmds, 0, sizeof( cmds ));
	for( int s = 0; s < n; s++ )
	{
		cmds[s].msec = (byte)ghost_msec;
		cmds[s].viewangles[1] = yaw;
		cmds[s].forwardmove = 320.0f;
		cmds[s].buttons = IN_FORWARD;
	}
	r = Plan_Sim( me, cmds, n, l - 1, l, &st, &d2 );
	return r == l;
}

/* A leap made sure of. The runner's own press, given at the runner's own
   place, lands only from the runner's own speed and line; Gordon comes a
   little off both, and fell short on a dozen maps (c1a3a, c1a4k, c4a1a,
   K13 PC). A TAS tunes one script a jump, by hand. Ours: from where the
   user is and as the user moves now, the run-up, the line, the tuck and
   the letting go in the air are varied in the game's own player physics
   till one lands where the runner landed (frame l), and that one is made.
   With the long jump module, the long jump too: crouch, then jump in the
   next step, as a player crosses Xen. 1 if one was found */
/* The engine gives a move only the things within 256 of the player, so a
   leap across a gulf saw no island there (c4a1f's, 750 away, K13 PC):
   those round the way to the landing added for the plan's own moves */
static void Plan_Far( edict_t *me, const vec3_t to )
{
	playermove_t *pm = svgame.pmove;
	vec3_t lo, hi;

	for( int x = 0; x < 3; x++ )
	{
		lo[x] = Q_min( me->v.origin[x], to[x] ) - 200.0f;
		hi[x] = Q_max( me->v.origin[x], to[x] ) + 200.0f;
	}
	for( int j = 1 + svs.maxclients; j < svgame.numEntities && pm->numphysent < MAX_PHYSENTS; j++ )
	{
		edict_t   *e = &svgame.edicts[j];
		physent_t *pe;
		model_t   *mod;
		int       had = 0;

		if( e->free || e->v.solid != SOLID_BSP || ( e->v.flags & FL_MONSTERCLIP ) || !BoundsIntersect( lo, hi, e->v.absmin, e->v.absmax ))
			continue;
		for( int k = 1; k < pm->numphysent && !had; k++ )
			had = pm->physents[k].info == j;
		if( had || !( mod = SV_ModelHandle( e->v.modelindex )) || mod->type != mod_brush )
			continue;
		pe = &pm->physents[pm->numphysent++];
		memset( pe, 0, sizeof( *pe ));
		Q_strncpy( pe->name, mod->name, sizeof( pe->name ));
		pe->info = j;
		pe->model = mod;
		VectorCopy( e->v.origin, pe->origin );
		VectorCopy( e->v.angles, pe->angles );
		pe->solid = e->v.solid;
		pe->skin = e->v.skin;
		pe->rendermode = e->v.rendermode;
		pe->movetype = e->v.movetype;
		pe->takedamage = e->v.takedamage;
	}
}

static int Plan_LeapFind( edict_t *me, int l, int lng, double now );

/* a lift sinking to where the user lands: planned as if down already, its top
   at the landing's feet. Planned where it hung, no leap onto c4a1e's plate
   was ever found: nine rounds of it, 100 s, K13 PC ds */
static int plan_sink;

static int Plan_Leap( edict_t *me, int l, int lng, double now )
{
	int had0 = svgame.pmove->numphysent, had, r, sunk = -1;
	float sunk_z = 0.0f;

	Plan_Far( me, ghost.f[l].org );
	had = svgame.pmove->numphysent;
	for( int p = 0; plan_sink > 0 && p < had; p++ )
		if( svgame.pmove->physents[p].info == plan_sink )
		{
			sunk = p;
			sunk_z = svgame.pmove->physents[p].origin[2];
			svgame.pmove->physents[p].origin[2] += ghost.f[l].org[2] - ( ghost.f[l].vz < 20.0f ? 18.0f : 36.0f ) - ( svgame.edicts[plan_sink].v.absmax[2] - 1.0f );
			break;
		}
	plan_grazing = 0;
	r = Plan_LeapFind( me, l, lng, now );
	/* (a small landing near and up, the full run past it: come to at less;
	   c2a5d's shelf, 16 wide, 142 on and 46 up, over a beam) */
	for( plan_speed = 250.0f; !r && !lng && plan_speed > 100.0f; plan_speed -= 50.0f )
		r = Plan_LeapFind( me, l, lng, now );
	plan_speed = 320.0f;
	if( !r && !lng )
	{
		plan_grazing = 1;
		if(( r = Plan_LeapFind( me, l, lng, now )))
			Bot_Say( "rp-bot: on %s that leap is a close one: none sure\n", bot.map );
	}
	if( sunk >= 0 )
		svgame.pmove->physents[sunk].origin[2] = sunk_z;
	svgame.pmove->numphysent = had0;
	plan_land = 0;
	plan_tol = 20.0f;
	plan_press = -1;
	return r;
}

/* the leap steered round in the air, as a runner does past a corner: off
   to one side, then the view turned at an even rate with the side key held.
   Tried when no straight one is found (c3a2c's core, between its pillars) */
static int Plan_Curve( edict_t *me, int l, float yaw, int n, double now )
{
	static const float rates[] = { 4.0f, 2.0f, 7.0f, 10.0f, 14.0f }, outs[] = { 15.0f, 5.0f, 25.0f, 35.0f, 50.0f };
	static const int   from[] = { 2, 6, 12 }, runs[] = { 0, 4, 8, 13 };
	usercmd_t cmds[PLAN_LONG];
	int       st, tried = 0;
	float     d2;

	for( int v = 0; v < 5 * 5 * 3 * 4 * 2 * 2; v++ )
	{
		int   side = v & 1 ? 1 : -1, d = v >> 1 & 1, w = v >> 2, k = runs[w % 4], b = from[w / 4 % 3];
		float rate = rates[w / 12 % 5], out = outs[w / 60];

		memset( cmds, 0, sizeof( cmds ));
		for( int s = 0; s < n; s++ )
		{
			usercmd_t *c = &cmds[s];
			int        in = s - k;

			c->msec = (byte)ghost_msec;
			c->viewangles[1] = yaw - side * out + ( in > b ? side * rate * ( in - b ) : 0.0f );
			if( in > b )
			{
				c->sidemove = side > 0 ? -320.0f : 320.0f;
				c->buttons = side > 0 ? IN_MOVELEFT : IN_MOVERIGHT;
			}
			else
			{
				c->forwardmove = 320.0f;
				c->buttons = IN_FORWARD;
			}
			if( in == 0 )
				c->buttons |= IN_JUMP;
			if( d && in >= 2 && in < 24 )
				c->buttons |= IN_DUCK;
		}
		plan_press = k;
		tried++;
		if( Plan_Sim( me, cmds, n, l - 1, l, &st, &d2 ) == l && ( plan_grazing || Plan_Sure( me, cmds, n, l )))
		{
			plan.n = Q_min( st + 2, n );
			memcpy( plan.cmd, cmds, sizeof( plan.cmd[0] ) * plan.n );
			plan.at = 0;
			plan.goal = l;
			plan.t = now;
			Bot_Say( "rp-bot: on %s a curved leap found: %d steps' run, %.0f out, %.0f a step from step %d, to the runner's frame %d in %.2f s (%d tried)\n", bot.map,
				k, -side * out, side * rate, b, l - ghost.start[ghost.tr], ( st + 1 ) * ghost_msec / 1000.0f, tried );
			return 1;
		}
	}
	return 0;
}

static int Plan_LeapFind( edict_t *me, int l, int lng, double now )
{
	static const float offs[] = { 0.0f, 4.0f, -4.0f, 9.0f, -9.0f, 16.0f, -16.0f };
	int       brakes[] = { 999, 24, 16, 10, 50, 36, 0, 0, 0, 0, 0 };
	usercmd_t cmds[PLAN_LONG];
	const ghostf_t *g = &ghost.f[l];
	float  dx = g->org[0] - me->v.origin[0], dy = g->org[1] - me->v.origin[1], d2;
	float  yaw = RAD2DEG( atan2f( dy, dx ));
	double t0 = Platform_DoubleTime( );
	int    tried = 0, st, n = ( lng || me->v.origin[2] - g->org[2] > 300.0f ) ? PLAN_LONG : 64;

	/* (a leap into a teleport, the frame before the runner is elsewhere:
	   passed through in the air, not landed on; c3a2c's core) */
	plan_land = g->ground ? 1 : 0;
	plan_tol = lng ? 40.0f : 24.0f;
	/* (a long flight's own time to let go: when its way there is flown at
	   the leap's speed. c4a1's first is 3 s, all six above come down
	   short of it or past, K13 PC) */
	int nb = 6;

	if( n == PLAN_LONG )
	{
		float d = sqrtf( dx * dx + dy * dy ), at = d / (( lng ? 560.0f : 320.0f ) * ghost_msec / 1000.0f );

		for( int q = -2; q <= 2; q++ )
			if( at + q * 2.0f > 50.0f )
				brakes[nb++] = (int)( at + q * 2.0f );
	}
	for( int b = 0; b < nb; b++ )
		for( int o = 0; o < (int)ARRAYSIZE( offs ); o++ )
			for( int k = 0; k <= 16; k++ )
				for( int d = 0; d < ( lng ? 1 : 2 ); d++ )
				{
					memset( cmds, 0, sizeof( cmds ));
					for( int s = 0; s < n; s++ )
					{
						usercmd_t *c = &cmds[s];
						int        in = s - k - lng; // steps since the press

						c->msec = (byte)ghost_msec;
						c->viewangles[1] = yaw + offs[o];
						c->forwardmove = in > brakes[b] ? -320.0f : in < 0 ? plan_speed : 320.0f;
						c->buttons = in > brakes[b] ? IN_BACK : IN_FORWARD;
						if( in == 0 )
							c->buttons |= IN_JUMP;
						if( lng ? ( in == -1 || in == 0 ) : ( d && in >= 2 && in < 24 ))
							c->buttons |= IN_DUCK;
					}
					tried++;
					plan_press = k + lng;
					if( Plan_Sim( me, cmds, n, l - 1, l, &st, &d2 ) == l && ( plan_grazing || lng || Plan_Sure( me, cmds, n, l )))
					{
						plan.n = Q_min( st + 2, n );
						memcpy( plan.cmd, cmds, sizeof( plan.cmd[0] ) * plan.n );
						plan.at = 0;
						plan.goal = l;
						plan.t = now;
						Bot_Say( "rp-bot: on %s a %sleap found: %d steps' run, line %+.0f, to the runner's frame %d in %.2f s (%d tried, %.1f ms)\n", bot.map,
							lng ? "long " : d ? "tucked " : "", k, offs[o], l - ghost.start[ghost.tr], ( st + 1 ) * ghost_msec / 1000.0f,
							tried, ( Platform_DoubleTime( ) - t0 ) * 1000.0 );
						Bot_Say( "rp-bot: the leap from (%.0f %.0f %.0f), down at (%.0f %.0f %.0f), for (%.0f %.0f %.0f)\n", me->v.origin[0], me->v.origin[1], me->v.origin[2],
							plan_end[0], plan_end[1], plan_end[2], g->org[0], g->org[1], g->org[2] );
						if( bot_fine > 0 )
						{
							plan_trace = 1;
							Plan_Sim( me, cmds, n, l - 1, l, &st, &d2 );
							plan_trace = 0;
						}
						return 1;
					}
				}
	return !lng && plan_speed >= 320.0f && Plan_Curve( me, l, yaw, n, now );
}

/* the moves a normal player has, each tried; the best kept in plan.
   1 if one takes the user on past frame i */
/* Two moves, one after the other, where no single one takes the user on: a
   step aside or back and from there the jump, as a player does at a
   corner or a lip the user is too near. First every short step that ends
   on floor somewhere new, then from each of those places the moves
   toward the runner's, all in the game's own physics; TWO_LOOK of them a
   frame, the user standing meanwhile, so no frame is held up by it. 100
   of 246 single searches had found nothing (K13 PC eh, ei) */
#define TWO_MID 24
#define TWO_STEP 40
#define TWO_LOOK 24
static int plan_lim, plan_near; // the last single search's bounds
static struct
{
	int       on, i, lim, near, a, k, nm, tried;
	int       best, best_step;
	float     best_d2;
	double    t;
	vec3_t    from;
	struct { vec3_t p; float yaw; int n, duck; } mid[TWO_MID];
	usercmd_t cmd[PLAN_LONG];
} two;

static void Two_Start( edict_t *me, int i, double now )
{
	memset( &two, 0, sizeof( two ));
	two.on = 1;
	two.i = two.best = i;
	two.lim = plan_lim;
	two.near = plan_near;
	two.best_d2 = 1e30f;
	two.t = now;
	VectorCopy( me->v.origin, two.from );
}

static int Two_First( usercmd_t *c, float yaw, int n, int duck )
{
	for( int s = 0; s < n + 4; s++ )
	{
		memset( &c[s], 0, sizeof( c[s] ));
		c[s].msec = (byte)ghost_msec;
		c[s].viewangles[1] = yaw;
		if( s < n ) // then 4 steps to a stand
		{
			c[s].forwardmove = 320.0f;
			c[s].buttons = IN_FORWARD;
		}
		if( duck )
			c[s].buttons |= IN_DUCK;
	}
	return n + 4;
}

/* a frame's share of the search: 1 while it goes on (the user stands), 2
   a way found and put in the plan, 0 none */
static int Two_Look( edict_t *me, double now )
{
	usercmd_t c[PLAN_LONG];
	int   st;
	float d2;

	if( Ghost_D2( &ghost.f[two.i], two.from ) > 1e8f || now - two.t > 8.0 || two.t > now
		|| fabsf( me->v.origin[0] - two.from[0] ) + fabsf( me->v.origin[1] - two.from[1] ) + fabsf( me->v.origin[2] - two.from[2] ) > 24.0f )
	{
		two.on = 0;
		return 0;
	}
	for( int look = 0; look < TWO_LOOK; look++ )
	{
		if( two.a < 48 ) // the first steps: 12 ways, 2 lengths, upright or crouched
		{
			float  yaw = ( two.a % 12 ) * 30.0f;
			int    n = two.a / 12 & 1 ? 16 : 7, duck = two.a >= 24, fresh = 1;
			vec3_t e, b;
			trace_t tr;

			two.a++;
			two.tried++;
			n = Two_First( c, yaw, n, duck ) - 4;
			if( two.nm >= TWO_MID || Plan_Sim( me, c, n + 4, two.i, two.i, &st, &d2 ) < 0 )
				continue;
			VectorCopy( plan_end, e );
			VectorCopy( e, b );
			b[2] -= 24.0f;
			tr = SV_Move( e, duck ? vec3_origin : me->v.mins, duck ? vec3_origin : me->v.maxs, b, MOVE_NOMONSTERS, me, false );
			if( tr.fraction >= 1.0f || e[2] < two.from[2] - 60.0f )
				continue; // no floor there
			for( int q = -1; q < two.nm; q++ )
			{
				const float *p = q < 0 ? two.from : two.mid[q].p;

				if( fabsf( p[0] - e[0] ) + fabsf( p[1] - e[1] ) + fabsf( p[2] - e[2] ) < 14.0f && ( q < 0 || two.mid[q].duck == duck ))
					fresh = 0;
			}
			if( !fresh )
				continue;
			VectorCopy( e, two.mid[two.nm].p );
			two.mid[two.nm].yaw = yaw;
			two.mid[two.nm].n = n;
			two.mid[two.nm].duck = duck;
			two.nm++;
			continue;
		}
		if( two.k < two.nm * 40 )
		{
			static const float offs[] = { 0.0f, 25.0f, -25.0f, 50.0f, -50.0f };
			int m = two.k / 40, w = two.k % 40, act = w / 5 % 4, n, r;
			int goal = Ghost_At( two.i, w >= 20 ? 0.4f : 1.0f );
			const ghostf_t *g;
			float dx, dy, dz, yaw, pitch;

			two.k++;
			two.tried++;
			if( goal > two.lim )
				goal = two.lim;
			g = &ghost.f[goal];
			dx = g->org[0] - two.mid[m].p[0];
			dy = g->org[1] - two.mid[m].p[1];
			dz = g->org[2] - two.mid[m].p[2];
			yaw = RAD2DEG( atan2f( dy, dx ));
			pitch = bound( -89.0f, -RAD2DEG( atan2f( dz, sqrtf( dx * dx + dy * dy ) + 1.0f )), 89.0f );
			n = Two_First( c, two.mid[m].yaw, two.mid[m].n, two.mid[m].duck );
			for( int s = 0; s < TWO_STEP; s++ )
			{
				usercmd_t *u = &c[n + s];

				memset( u, 0, sizeof( *u ));
				u->msec = (byte)ghost_msec;
				u->viewangles[0] = pitch;
				u->viewangles[1] = s < 8 ? yaw + offs[w % 5] : yaw;
				u->forwardmove = 320.0f;
				u->buttons = IN_FORWARD;
				if(( act == 1 || act == 2 ) && s == 3 ) // a step's run, then up
					u->buttons |= IN_JUMP;
				if(( act == 2 && s >= 5 && s < 28 ) || act == 3 )
					u->buttons |= IN_DUCK;
			}
			n += TWO_STEP;
			r = Plan_Sim( me, c, n, two.i, two.lim, &st, &d2 );
			if( r > two.best || ( r == two.best && r > two.i && ( st < two.best_step || ( st == two.best_step && d2 < two.best_d2 ))))
			{
				two.best = r;
				two.best_step = st;
				two.best_d2 = d2;
				memcpy( two.cmd, c, sizeof( c[0] ) * n );
			}
			continue;
		}
		two.on = 0;
		if( two.best <= two.i + 2 || two.best <= two.near )
		{
			Bot_Say( "rp-bot: on %s no two moves take him on either from the runner's frame %d (%d tried, %d places)\n", bot.map,
				two.i - ghost.start[ghost.tr], two.tried, two.nm );
			return 0;
		}
		plan.n = Q_min( two.best_step + 3, PLAN_LONG );
		memcpy( plan.cmd, two.cmd, sizeof( plan.cmd[0] ) * plan.n );
		plan.at = 0;
		plan.goal = two.best;
		plan.t = now;
		Bot_Say( "rp-bot: on %s two moves found: to the runner's frame %d (from %d) in %.2f s (%d tried, %d places)\n", bot.map,
			two.best - ghost.start[ghost.tr], two.i - ghost.start[ghost.tr], plan.n * ghost_msec / 1000.0f, two.tried, two.nm );
		return 2;
	}
	return 1;
}

static int plan_again; // stepped back: a move looked for anew from there
static int Plan_Find( edict_t *me, int i, double now )
{
	static const float offs[] = { 0.0f, 25.0f, -25.0f, 50.0f, -50.0f, 90.0f, -90.0f, 135.0f, -135.0f, 180.0f };
	static const float firsts[] = { 0.25f, 0.6f, 1.5f }; // the turn held, then straight at the place
	static const float pitches[] = { 0.0f, -60.0f, 60.0f }; // as aimed; looking up; looking down (a ladder)
	enum { A_RUN, A_JUMP, A_CJUMP, A_CRAWL, A_JUMP_LATE, A_N };
	usercmd_t cmds[PLAN_MAX], best_cmds[PLAN_MAX];
	int   end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, lim = i, near = i, goal, best = i, best_step = 0, tried = 0;
	float best_d2 = 1e30f, ty, tp;
	double t0 = Platform_DoubleTime( );
	int   npitch = ( me->v.movetype == MOVETYPE_FLY ) ? 3 : 1;

	{
		int far = Ghost_Lim( me->v.origin, i );

		while( lim < end && lim < far && ghost.f[lim + 1].t - ghost.f[i].t <= ( me->v.movetype == MOVETYPE_FLY ? 1.2f : 4.0f ))
			lim++; // (off a ladder's top onto its floor, never a leap across its hole, c1a1d, K13 PC)
	}
	/* never past a jump of the route's more than half a second on: come to
	   at a run and jumped there; a plan that ran on over the edge had
	   "passed" it, and the user fell (c1a1d's beam, K13 PC) */
	for( int j = i + 2; j <= lim; j++ )
		if(( ghost.f[j].btn & IN_JUMP ) && !( ghost.f[j - 1].btn & IN_JUMP ) && ghost.f[j].t - ghost.f[i].t > 0.5f )
		{
			/* (and short of it by a run-up: set down at c1a4k's leap at
			   147 a second, the user fell in the gap) */
			lim = j - 1;
			while( lim > i + 3 && Ghost_D2( &ghost.f[lim], ghost.f[j].org ) < 80.0f * 80.0f )
				lim--;
			break;
		}
	/* a way on is one to a place the user isn't at already: at a grate shut
	   in a vent each "way" was the 20 units the user stood within, and
	   the crowbar never swung (c1a1c, K13 PC) */
	for( int j = i; j <= lim && j < i + 40; j++ )
		if( Ghost_D2( &ghost.f[j], me->v.origin ) < 21.0f * 21.0f )
			near = j;
	/* aimed at: the runner's place 1 s on */
	goal = Ghost_At( i, 1.0f );
	if( goal > lim )
		goal = lim;
	{
		const ghostf_t *g = &ghost.f[goal];
		float dx = g->org[0] - me->v.origin[0], dy = g->org[1] - me->v.origin[1], dz = g->org[2] - me->v.origin[2];

		ty = RAD2DEG( atan2f( dy, dx ));
		tp = -RAD2DEG( atan2f( dz, sqrtf( dx * dx + dy * dy ) + 1.0f ));
	}
	for( int o = 0; o < (int)( sizeof( offs ) / sizeof( offs[0] )); o++ )
		for( int f = 0; f < 3; f++ )
			for( int a = 0; a < A_N; a++ )
				for( int p = 0; p < npitch; p++ )
				{
					int   n = PLAN_MAX, s1 = (int)( firsts[f] * 1000.0f / ghost_msec ), r, st;
					float d2;

					if( o == 0 && f > 0 )
						continue; // straight on is straight on
					for( int s = 0; s < n; s++ )
					{
						usercmd_t *c = &cmds[s];
						int first = s < s1;

						memset( c, 0, sizeof( *c ));
						c->msec = (byte)ghost_msec;
						c->viewangles[1] = first ? ty + offs[o] : ty;
						c->viewangles[0] = bound( -89.0f, ( p == 0 ? tp : pitches[p] ), 89.0f );
						c->forwardmove = 320.0f;
						c->buttons = IN_FORWARD;
						if(( a == A_JUMP || a == A_CJUMP ) && s == 0 )
							c->buttons |= IN_JUMP;
						if( a == A_CJUMP && s >= 2 && s < 24 )
							c->buttons |= IN_DUCK;
						if( a == A_CRAWL )
							c->buttons |= IN_DUCK;
						if( a == A_JUMP_LATE && s == s1 )
							c->buttons |= IN_JUMP;
					}
					tried++;
					r = Plan_Sim( me, cmds, n, i, lim, &st, &d2 );
					if( r > best || ( r == best && r > i && ( st < best_step || ( st == best_step && d2 < best_d2 ))))
					{
						best = r;
						best_step = st;
						best_d2 = d2;
						memcpy( best_cmds, cmds, sizeof( cmds ));
					}
				}
	plan_lim = lim;
	plan_near = near;
	if( best <= i + 2 || best <= near )
	{
		Bot_Say( "rp-bot: on %s no move a player has takes him on from the runner's frame %d (%d tried, %.1f ms)\n", bot.map,
			i - ghost.start[ghost.tr], tried, ( Platform_DoubleTime( ) - t0 ) * 1000.0 );
		plan.next_t = now + 1.0;
		/* none from here: a step back, where there is floor behind the user,
		   and on again, as a player does. Stopped dead on the crease of
		   c1a2's sloped vent the user had no way on, and one at a crawl
		   (K13 PC) */
		if( me->v.flags & FL_ONGROUND )
		{
			float  y = DEG2RAD( ty );
			vec3_t a, b;
			trace_t tr;

			float  px = ghost.f[i].org[0] - me->v.origin[0], py = ghost.f[i].org[1] - me->v.origin[1], pd = sqrtf( px * px + py * py );
			float  go = -320.0f, far = 96.0f;
			int    ok = 1;

			/* (the runner's place in plain reach over one floor: straight to it,
			   never back. Past it by a landing's speed, the user stepped
			   back from it twice and off the platform's far edge, 24 looked
			   at and 80 gone. c4a1e, K13 PC ep) */
			if( ghost.f[i].ground && pd > 20.0f && pd < 160.0f && fabsf( ghost.f[i].org[2] - me->v.origin[2] ) < 20.0f && !( me->v.flags & FL_DUCKING ))
			{
				VectorCopy( me->v.origin, a );
				a[2] += 1.0f;
				VectorSet( b, a[0] + px, a[1] + py, a[2] );
				tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NORMAL, me, false );
				if( !tr.startsolid && tr.fraction >= 1.0f )
				{
					go = 200.0f;
					far = pd;
					ty = RAD2DEG( atan2f( py, px ));
				}
			}
			y = DEG2RAD( ty );
			for( float s = 24.0f; ok && s <= far; s += 24.0f )
			{
				float w = go < 0.0f ? -s : s;

				VectorSet( a, me->v.origin[0] + cosf( y ) * w, me->v.origin[1] + sinf( y ) * w, me->v.origin[2] + 1.0f );
				VectorCopy( a, b );
				b[2] -= 20.0f;
				tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
				/* (a wall behind the user past the first step only stops the user) */
				if( tr.startsolid && go < 0.0f && s > 24.0f )
					break;
				ok = !tr.startsolid && tr.fraction < 1.0f;
			}
			if( ok )
			{
				int n = (int)(( go > 0.0f ? pd / 200.0f * 1000.0f + 60.0f : 350.0f ) / ghost_msec );

				if( n > PLAN_MAX )
					n = PLAN_MAX;
				for( int s = 0; s < n; s++ )
				{
					usercmd_t *c = &plan.cmd[s];

					memset( c, 0, sizeof( *c ));
					c->msec = (byte)ghost_msec;
					c->viewangles[1] = ty;
					c->forwardmove = go;
					c->buttons = ( go > 0.0f ? IN_FORWARD : IN_BACK ) | (( me->v.flags & FL_DUCKING ) ? IN_DUCK : 0 );
				}
				plan.n = n;
				plan.at = 0;
				plan.goal = i;
				plan.t = now;
				plan_again = 1; // and from there a move looked for anew
			}
		}
		return 0;
	}
	plan.n = best_step + 3 < PLAN_MAX ? best_step + 3 : PLAN_MAX;
	memcpy( plan.cmd, best_cmds, sizeof( plan.cmd[0] ) * plan.n );
	plan.at = 0;
	plan.goal = best;
	plan.t = now;
	{
		const usercmd_t *c = &best_cmds[0];
		Bot_Say( "rp-bot: on %s a way on found: %s%s%s, yaw %.0f pitch %.0f, to the runner's frame %d (from %d) in %.2f s (%d tried, %.1f ms)\n", bot.map,
			( c->buttons & IN_JUMP ) ? "jump " : "", ( best_cmds[3].buttons & IN_DUCK ) ? "duck " : "", "run",
			c->viewangles[1], c->viewangles[0], best - ghost.start[ghost.tr], i - ghost.start[ghost.tr],
			( best_step + 1 ) * ghost_msec / 1000.0f, tried, ( Platform_DoubleTime( ) - t0 ) * 1000.0 );
	}
	return 1;
}

/* each bot frame: whether the runner's track steers the user now (the
   move kept for CL_CreateCmd); 0 hands the frame to the route */
/* the button the route's frame g looks at: the one nearest its look, in reach */
static edict_t *Ghost_Button( edict_t *me, const ghostf_t *g )
{
	edict_t *best = NULL;
	float bd = 100.0f;

	for( int e = 1; e < svgame.numEntities; e++ )
	{
		edict_t *b = &svgame.edicts[e];
		const char *n;
		vec3_t p, q;
		float d;

		if( b->free || !b->v.classname )
			continue;
		n = SV_GetString( b->v.classname );
		/* (a wheel or a handle made of a door that opens to the use key
		   alone and works something else: c1a2c's freezer valve) */
		if( Q_strcmp( n, "func_button" ) && Q_strcmp( n, "func_rot_button" )
			&& ( Q_strcmp( n, "func_door_rotating" ) || !( b->v.spawnflags & 256 ) || !b->v.target ))
			continue;
		for( int x = 0; x < 3; x++ )
		{
			p[x] = me->v.origin[x] + me->v.view_ofs[x];
			q[x] = bound( b->v.absmin[x], p[x], b->v.absmax[x] ) - p[x];
		}
		d = VectorLength( q );
		{
			float yaw = DEG2RAD( g->ang[1] ), h = sqrtf( q[0] * q[0] + q[1] * q[1] );

			if( h > 8.0f && d > 64.0f && ( q[0] * cosf( yaw ) + q[1] * sinf( yaw )) < 0.5f * h )
				d += 60.0f; // behind or beside the look
		}
		if( d < bd )
		{
			bd = d;
			best = b;
		}
	}
	return best;
}

/* in the use key's reach (the game's 64 round the user), in a clear line */
static int Ghost_Reach( edict_t *me, edict_t *b )
{
	vec3_t  q, e;
	float   d = 0.0f;
	trace_t tr;

	if( !b )
		return 0;
	for( int x = 0; x < 3; x++ )
	{
		float v = bound( b->v.absmin[x], me->v.origin[x], b->v.absmax[x] ) - me->v.origin[x];

		d += v * v;
		e[x] = me->v.origin[x] + me->v.view_ofs[x];
		q[x] = ( b->v.absmin[x] + b->v.absmax[x] ) * 0.5f;
	}
	if( d > 56.0f * 56.0f )
		return 0;
	tr = SV_Move( e, vec3_origin, vec3_origin, q, MOVE_NOMONSTERS, me, false );
	return tr.fraction >= 1.0f || tr.ent == b;
}

/* when the use key last went down on the runner's clock, not at a button
   of the story */
static double ghost_used_t;

static float Ghost_ButtonState( const edict_t *b )
{
	return b->v.frame * 1000.0f + VectorLength( b->v.velocity ) + VectorLength( b->v.avelocity )
		+ b->v.origin[0] + b->v.origin[1] * 3.0f + b->v.origin[2] * 7.0f + b->v.angles[0] + b->v.angles[1] * 3.0f + b->v.angles[2] * 7.0f;
}

/* the test chamber's sample cart, pushed into the beam: beside it, the use
   key held and walked along, so it goes at the pace (the game's
   CPushable: a held use gives it the player's own speed). The cart is
   never at the runner's cart's place to the unit, so its own place is
   steered by, never the keys (c1a0e, K13 PC: the accident never began).
   1 while it has the user */
static int Ghost_Cart( edict_t *me, double now )
{
	edict_t *c = NULL;
	float cx, dx, dy, vx, vy;

	for( int e = 1; e < svgame.numEntities && !c; e++ )
		if( !svgame.edicts[e].free && svgame.edicts[e].v.targetname && !Q_strcmp( SV_GetString( svgame.edicts[e].v.targetname ), "sample_cart2" ))
			c = &svgame.edicts[e];
	if( !c || c->v.absmin[2] < -400.0f || ghost.cart_t < 0.0 )
		return 0;
	if( !ghost.cart_t )
	{
		ghost.cart_t = now;
		Bot_Say( "rp-bot: on %s the sample cart is up, at %.0f %.0f %.0f\n", bot.map, c->v.absmin[0], c->v.absmin[1], c->v.absmin[2] );
	}
	cx = ( c->v.absmin[0] + c->v.absmax[0] ) * 0.5f;
	if( now - ghost.cart_t < 6.0 )
		return 0; // its fence still opening
	if( cx > 1530.0f || now - ghost.cart_t > 90.0 )
	{
		Bot_Say( "rp-bot: on %s the sample cart %s, at %.0f\n", bot.map, cx > 1530.0f ? "is in the beam" : "would not go", cx );
		ghost.cart_t = -1.0;
		ghost.done_t = now;
		return 0;
	}
	dx = cx - 10.0f - me->v.origin[0];
	dy = c->v.absmin[1] - 22.0f - me->v.origin[1];
	if( dx * dx + dy * dy > 400.0f * 400.0f )
		return 0;
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	ghost.cmd.viewangles[0] = 20.0f;
	ghost.cmd.viewangles[1] = 90.0f; // at the cart: the user walks its south side
	if( fabsf( dx ) < 40.0f && fabsf( dy ) < 14.0f )
	{
		vx = 130.0f; // toward the beam
		vy = dy * 4.0f;
		ghost.cmd.buttons = IN_USE;
	}
	else
	{
		vx = bound( -200.0f, dx * 5.0f, 200.0f );
		vy = bound( -200.0f, dy * 5.0f, 200.0f );
	}
	ghost.cmd.forwardmove = vy;
	ghost.cmd.sidemove = vx; // facing +y, the right is +x
	ghost.best_t = now;
	ghost.on = __LINE__;
	return 1;
}

/* a lift of the story, already sent off by its lever: run at it, jumped on
   over the edge, stood on till it stops at the frame's place, as a player
   rides it (c1a1c's long cargo lift; the runner leapt past it down the
   shaft, and Gordon waited on it with the lever never pulled, K13 PC).
   0 when it is done with */
/* A person the way needs, asked along and led there, as a player does:
   c1a0c's scanner door opens to a scientist's eye alone. The first such
   place (must 4): the user is stood by till the user has had the say
   (31 s of the level's own talk; a scientist in a script can't follow),
   then the use key; off along the way to see whether the user comes,
   back to ask again if not (a second press on one who follows would
   stop the user, so it is never pressed blind). The next: waited at
   till the user has caught up. 1 while it has the move, 0 once done. */
static int    lead_i = -1, lead_again = -1; // where the user was asked; the place the user is asked again
static int    rev_to = -1, rev_at; // walked back along the way to there; the place on it the user makes for
static double rev_t;
static vec3_t rev_o, lead_was; // where the user stood when gone back for; and when last seen to move
static float  lead_bq; // the nearest who the user leads has come since waited for
static double lead_bt, lead_st; // when; and when the place was last told
static int    rev_n; // times gone back for on this map
static int    rev_ask; // asked this time: fetched before, and the user hasn't moved since
static int    fetch_i = -1, fetch_s, fetch_e; // the place the user goes up to the user from; 0 going, 1 asked or seen to, 2 back; the enemy shot at
static double fetch_t, fetch_ft;
static int Ghost_Lead( edict_t *me, int i, double now )
{
	const ghostf_t *g = &ghost.f[i], *to = g;
	edict_t *s = ghost.lead_e > 0 && ghost.lead_e < svgame.numEntities ? &svgame.edicts[ghost.lead_e] : NULL;
	float dx, dy, d;

	if( s && ( s->free || s->v.deadflag != DEAD_NO ))
		s = NULL;
	if( ghost.lead_s == 3 && !s )
	{
		ghost.lead_t = 0.0; // the user never came, or is dead
		ghost.lead_s = 0;
		return 0;
	}
	if( !ghost.lead_t )
	{
		ghost.lead_t = now;
		Bot_Say( "rp-bot: on %s %s\n", bot.map, s ? "waits for who he leads" : "stands by someone the way needs" );
	}
	if( s && ghost.lead_s == 3 )
	{
		dx = s->v.origin[0] - g->org[0];
		dy = s->v.origin[1] - g->org[1];
		if( dx * dx + dy * dy < 150.0f * 150.0f || now - ghost.lead_t > 25.0 )
		{
			Bot_Say( "rp-bot: on %s who he leads is %.0f from the place after %.1f s\n", bot.map, sqrtf( dx * dx + dy * dy ), now - ghost.lead_t );
			ghost.lead_e = 0;
			ghost.lead_t = 0.0;
			ghost.lead_s = 0;
			return 0;
		}
	}
	/* (asked once and gone on, the place's vel says: the door just opened, the
	   user stands in the doorway, and no step away from the user can be
	   made to see the user follow. Asked over and over the user was told
	   to stay every second time, c2a5f, K13 PC ed. 4 s first, for the
	   script to end) */
	else if( ghost.lead_s == 1 && ( g->vel[0] > 0.0f || i == lead_again ) && s )
	{
		Bot_Say( "rp-bot: on %s asked once, gone on\n", bot.map );
		ghost.lead_s = 3;
		ghost.lead_t = 0.0;
		return 0;
	}
	else if( ghost.lead_s == 0 && now - ghost.lead_t > ( g->vel[0] > 0.0f ? 4.0 : ghost.lead_n ? 0.5 : 32.0 ))
	{
		float bd = 100.0f * 100.0f;

		s = NULL;
		for( int j = 1; j < svgame.numEntities; j++ )
		{
			edict_t *q = &svgame.edicts[j];
			float qx, qy;

			if( q->free || !q->v.classname || q->v.deadflag != DEAD_NO || q->v.health <= 0.0f
				|| ( Q_strcmp( SV_GetString( q->v.classname ), "monster_scientist" ) && Q_strcmp( SV_GetString( q->v.classname ), "monster_barney" )))
				continue;
			qx = q->v.origin[0] - me->v.origin[0];
			qy = q->v.origin[1] - me->v.origin[1];
			if( fabsf( q->v.origin[2] - me->v.origin[2] ) < 60.0f && qx * qx + qy * qy < bd )
			{
				bd = qx * qx + qy * qy;
				s = q;
			}
		}
		if( s )
		{
			vec3_t c, a;

			for( int x = 0; x < 3; x++ )
				c[x] = ( s->v.absmin[x] + s->v.absmax[x] ) * 0.5f - me->v.origin[x] - me->v.view_ofs[x];
			VectorAngles( c, a );
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[0] = -a[0] < -180.0f ? -a[0] + 360.0f : -a[0];
			ghost.cmd.viewangles[1] = a[1];
			/* (looked at a moment, stepped up to if out of the use
			   key's 64, then asked) */
			if( bd > 56.0f * 56.0f && now - ghost.lead_t < ( g->vel[0] > 0.0f ? 7.5 : ghost.lead_n ? 3.5 : 35.0 ))
				ghost.cmd.forwardmove = 150.0f;
			else if( now - ghost.lead_t > ( g->vel[0] > 0.0f ? 4.3 : ghost.lead_n ? 0.8 : 32.3 ))
			{
				ghost.cmd.buttons = IN_USE;
				ghost.lead_e = (int)( s - svgame.edicts );
				VectorCopy( s->v.origin, ghost.lead_o );
				ghost.lead_n++;
				lead_i = i;
				ghost.lead_s = 1;
				ghost.lead_t = now;
				Bot_Say( "rp-bot: on %s asks %s along, %.0f from him, time %d\n", bot.map, SV_GetString( s->v.classname ), sqrtf( bd ), ghost.lead_n );
			}
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		if( now - ghost.lead_t > 60.0 )
			return 0;
	}
	else if( ghost.lead_s == 1 )
	{
		if( !s )
			return 0;
		dx = s->v.origin[0] - ghost.lead_o[0];
		dy = s->v.origin[1] - ghost.lead_o[1];
		if( dx * dx + dy * dy > 40.0f * 40.0f || ghost.lead_n > 8 )
		{
			Bot_Say( "rp-bot: on %s he %s after %.1f s\n", bot.map, ghost.lead_n > 8 ? "never comes" : "comes along", now - ghost.lead_t );
			ghost.lead_s = 3;
			ghost.lead_t = 0.0;
			if( ghost.lead_n > 8 )
				ghost.lead_e = 0;
			return 0;
		}
		if( now - ghost.lead_t > 6.0 )
		{
			ghost.lead_s = 2;
			ghost.lead_t = now;
		}
		if( now - ghost.lead_t > 0.3 )
			to = &ghost.f[Ghost_At( i + 1, 1.1f )];
	}
	else if( ghost.lead_s == 2 )
	{
		dx = g->org[0] - me->v.origin[0];
		dy = g->org[1] - me->v.origin[1];
		if( dx * dx + dy * dy < 20.0f * 20.0f || now - ghost.lead_t > 6.0 )
		{
			ghost.lead_s = 0;
			ghost.lead_t = now;
		}
	}
	dx = to->org[0] - me->v.origin[0];
	dy = to->org[1] - me->v.origin[1];
	d = sqrtf( dx * dx + dy * dy );
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	VectorCopy( to->ang, ghost.cmd.viewangles );
	if( d > 14.0f )
	{
		ghost.cmd.viewangles[1] = RAD2DEG( atan2f( dy, dx ));
		ghost.cmd.forwardmove = d > 60.0f ? 270.0f : 120.0f;
	}
	ghost.best_t = now;
	ghost.on = __LINE__;
	return 1;
}

/* the frame the user was at when an enemy barred the way, fought there; -1 none */
static int    foe_i = -1, foe_e;
static float  foe_r = 250.0f; // how far off it is fought still
static int    foe_had[32], foe_nhad; // those fought for someone's sake on this map, once each

/* a map where somebody is led: a guard drops whoever the user follows for
   any enemy the user has seen, and stands where the way to it ends till
   it is dead (the game's own AI: c2a5f's, "Chase Enemy, Task 8", at an
   alien grunt on the level below, K13 PC ex). So what would hold the
   user is fought when Gordon passes in sight of it, as a player clears
   the way first */
static qboolean Ghost_Holds( const char *n )
{
	/* (a scientist hides from the least of them: c2a4e's from a headcrab) */
	static const char *const who[] = { "monster_alien_slave", "monster_alien_grunt", "monster_human_grunt", "monster_headcrab", "monster_zombie",
		"monster_houndeye", "monster_bullchicken", "monster_human_assassin" };

	for( int k = 0; k < (int)ARRAYSIZE( who ); k++ )
		if( !Q_strcmp( n, who[k] ))
			return 1;
	return 0;
}

/* the enemies the one the user leads has seen. A follower drops following
   for any enemy the user remembers and stands where the way to it ends
   till it is dead (the game's own rule: the sight is 2048, the memory
   has no end), and c2a5f's guard saw a grunt 1500 off that Gordon had
   walked past, K13 PC fa. So what the user has seen is kept, and fought
   when Gordon sees it too */
static struct { int e, tries; } his_foe[32];
static int his_nfoe;

/* a clear line for eyes and shots, doors and walls of the map's own parts
   counted, a pane not: the bot's own look goes through them all, and it
   shot 60 s at a grunt behind c2a4e's shut door, K13 PC fd */
static int Ghost_Sees( const edict_t *who, const vec3_t from, const vec3_t to )
{
	trace_t tr = SV_Move( from, vec3_origin, vec3_origin, to, MOVE_NOMONSTERS, (edict_t *)who, false );

	return tr.fraction >= 0.98f || ( tr.ent && tr.ent != svgame.edicts && ( tr.ent->v.rendermode != kRenderNormal || !Q_strcmp( SV_ClassName( tr.ent ), "func_breakable" )));
}

/* a body seen: its middle, or its head as the game's own sight has it
   (eyes to eyes). c2a5f's grunt on the roof showed only its head over the
   edge: it held the guard there, and Gordon passed it by, K13 PC fj */
static int Ghost_SeesBody( const edict_t *who, const vec3_t from, const edict_t *e )
{
	vec3_t to;

	VectorAverage( e->v.absmin, e->v.absmax, to );
	if( Ghost_Sees( who, from, to ))
		return 1;
	VectorAdd( e->v.origin, e->v.view_ofs, to );
	if( Ghost_Sees( who, from, to ))
		return 1;
	to[2] = e->v.absmax[2] - 10.0f;
	return Ghost_Sees( who, from, to );
}

/* whether a monster stands in sight of the way the user and who the user
   asks along (4) take together: from the first such place still to come
   to the last, looked from every 4th frame at a man's eyes, within the
   2,048 a follower sees */
static int Ghost_WillSee( const edict_t *e )
{
	int    a = -1, b = -1, end = ghost.start[ghost.tr] + ghost.len[ghost.tr];
	vec3_t to;

	for( int k = ghost.start[ghost.tr]; k < end; k++ )
		if( ghost.f[k].must == 4 )
		{
			if( a < 0 )
				a = k;
			b = k;
		}
	VectorSet( to, e->v.origin[0], e->v.origin[1], e->v.absmax[2] - 12.0f );
	for( int k = a; a >= 0 && k <= b; k += 4 )
	{
		vec3_t  eye;
		trace_t tr;

		VectorSet( eye, ghost.f[k].org[0], ghost.f[k].org[1], ghost.f[k].org[2] + 28.0f );
		if( VectorDistance( eye, to ) > 2048.0f )
			continue;
		tr = SV_Move( eye, vec3_origin, vec3_origin, to, MOVE_NOMONSTERS, NULL, false );
		if( !tr.startsolid && tr.fraction >= 1.0f )
			return 1;
	}
	return 0;
}

static int Ghost_HisFoe( const edict_t *me )
{
	const edict_t *s;
	vec3_t eye, his;

	if( ghost.lead_s != 3 || ghost.lead_e <= 0 || ghost.lead_e >= svgame.numEntities || svgame.edicts[ghost.lead_e].free )
		return 0;
	s = &svgame.edicts[ghost.lead_e];
	VectorAdd( me->v.origin, me->v.view_ofs, eye );
	VectorAdd( s->v.origin, s->v.view_ofs, his );
	for( int i = 1 + svs.maxclients; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];
		vec3_t to;
		int    q;

		if( e->free || e == s || e->v.deadflag != DEAD_NO || e->v.health <= 0.0f || e->v.takedamage == DAMAGE_NO || !Ghost_Holds( SV_ClassName( e )))
			continue;
		VectorAverage( e->v.absmin, e->v.absmax, to );
		for( q = 0; q < his_nfoe && his_foe[q].e != i; q++ );
		if( q == his_nfoe )
		{
			if( q == (int)ARRAYSIZE( his_foe ) || VectorDistance( to, his ) > 2048.0f || !Ghost_SeesBody( s, his, e ))
				continue;
			his_foe[q].e = i;
			his_foe[q].tries = 0;
			his_nfoe++;
			Bot_Say( "rp-bot: on %s who he leads sees a %s %d, %.0f from him at (%.0f %.0f %.0f)\n", bot.map, SV_ClassName( e ), i,
				VectorDistance( to, his ), e->v.origin[0], e->v.origin[1], e->v.origin[2] );
		}
		if( his_foe[q].tries < 3 && VectorDistance( to, eye ) < 2300.0f && Ghost_SeesBody( me, eye, e ))
		{
			his_foe[q].tries++;
			return i;
		}
	}
	return 0;
}

static qboolean Ghost_Escort( void )
{
	static int      n = -1;
	static char     map[64];
	static qboolean yes;

	if( n != ghost.n || Q_strcmp( map, bot.map ))
	{
		n = ghost.n;
		Q_strncpy( map, bot.map, sizeof( map ));
		foe_nhad = his_nfoe = 0;
		yes = false;
		for( int i = 0; i < ghost.n && !yes; i++ )
			yes = ghost.f[i].must == 4;
	}
	return yes;
}
static double foe_t;

/* a crate a player pushes to climb on (23): from the place in the frame's
   vel to the frame's own, the user behind it and in line with it, till
   it is there, or has gone over an edge (the push goes on from below by
   the next such frame). c2a3b: the way on is a duct 96 up, a crouched
   jump makes 63, and the crate for it stands on the floor above; the
   runner pushed it the length of the hall, and Gordon jumped at the
   wall under the duct till the route put the user in it, K13 PC dn. 0
   when done */
static int Ghost_Push( edict_t *me, const ghostf_t *g, double now )
{
	static double rest_t;
	static float  rest_l;
	edict_t *e = NULL;
	float ux = g->org[0] - g->vel[0], uy = g->org[1] - g->vel[1], ul = sqrtf( ux * ux + uy * uy );
	float bd = 1e30f, cx, cy, al, pm, left, tx, ty, ya, fw, sd;

	if( ul < 1.0f )
		return 0;
	ux /= ul;
	uy /= ul;
	for( int j = svgame.globals->maxClients + 1; j < svgame.numEntities; j++ )
	{
		edict_t *b = &svgame.edicts[j];
		float x, y, d;

		if( b->free || b->v.size[0] > 90.0f || Q_strcmp( SV_GetString( b->v.classname ), "func_pushable" ))
			continue;
		x = ( b->v.absmin[0] + b->v.absmax[0] ) * 0.5f;
		y = ( b->v.absmin[1] + b->v.absmax[1] ) * 0.5f;
		if( fabsf(( x - g->org[0] ) * uy - ( y - g->org[1] ) * ux ) > 80.0f || ( x - g->org[0] ) * ux + ( y - g->org[1] ) * uy > 40.0f )
			continue;
		d = ( x - me->v.origin[0] ) * ( x - me->v.origin[0] ) + ( y - me->v.origin[1] ) * ( y - me->v.origin[1] );
		if( d < bd && d < 700.0f * 700.0f )
		{
			bd = d;
			e = b;
		}
	}
	if( !ghost.use_t )
	{
		ghost.use_t = rest_t = now;
		rest_l = 1e9f;
		Bot_Say( "rp-bot: on %s %s\n", bot.map, e ? "a crate to push" : "no crate to push here" );
	}
	if( !e )
		return 0;
	cx = ( e->v.absmin[0] + e->v.absmax[0] ) * 0.5f;
	cy = ( e->v.absmin[1] + e->v.absmax[1] ) * 0.5f;
	left = ( g->org[0] - cx ) * ux + ( g->org[1] - cy ) * uy;
	al = ( cx - me->v.origin[0] ) * ux + ( cy - me->v.origin[1] ) * uy;
	pm = ( me->v.origin[0] - cx ) * -uy + ( me->v.origin[1] - cy ) * ux;
	if( fabsf( left - rest_l ) > 2.0f )
	{
		rest_l = left;
		rest_t = now;
	}
	{
		int fell = ( me->v.flags & FL_ONGROUND ) && e->v.absmin[2] < me->v.absmin[2] - 40.0f;

		if( left < 3.0f || ( fell && now - rest_t > 0.5 ) || ( left < 40.0f && now - rest_t > 2.0 ) || now - rest_t > 12.0 || now - ghost.use_t > 90.0 )
		{
			Bot_Say( "rp-bot: on %s the crate pushed: %s, %.0f from its place, after %.1f s\n", bot.map, fell ? "over the edge" : left < 40.0f ? "there" : "it stuck", left, now - ghost.use_t );
			return 0;
		}
		ya = atan2f( uy, ux );
		memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
		ghost.cmd.viewangles[0] = 20.0f;
		ghost.cmd.viewangles[1] = RAD2DEG( ya );
		if( fell )
			tx = -me->v.velocity[0], ty = -me->v.velocity[1]; // over the edge: the user stops at it
		else if( al < e->v.size[0] * 0.5f + 14.0f )
		{
			/* beside it or before it: out to its side, then round behind it */
			float s = pm < 0.0f ? -1.0f : 1.0f, out = fabsf( pm ) < e->v.size[1] * 0.5f + 18.0f ? 60.0f : 0.0f;

			tx = -uy * s * out * 4.0f - ( out ? 0.0f : ux * 200.0f );
			ty = ux * s * out * 4.0f - ( out ? 0.0f : uy * 200.0f );
		}
		else
		{
			/* lined up first, a step back from it; then on, and the way sideways
			   is the crate's (the game gives it all the speed): it is that
			   which brings the crate back to its line. c2a3b's went 40 off
			   it with the user behind, and jammed at the doorway */
			static double in_t;

			if( in_t > now )
				in_t = 0.0;
			float off = ( cx - g->org[0] ) * -uy + ( cy - g->org[1] ) * ux, h = e->v.size[0] * 0.5f + 16.0f, c, go;
			float pv = me->v.velocity[0] * -uy + me->v.velocity[1] * ux;

			if( al > h + 6.0f && now - in_t > 0.7 && !( fabsf( pm ) < 4.0f && fabsf( pv ) < 25.0f ))
			{
				c = bound( -120.0f, -pm * 7.0f, 120.0f );
				go = bound( -150.0f, ( al - h - 16.0f ) * 6.0f, 200.0f );
			}
			else
			{
				in_t = now;
				c = al < h + 4.0f ? bound( -40.0f, -off * 4.0f, 40.0f ) + ( fabsf( pm ) > 12.0f ? bound( -60.0f, -pm * 4.0f, 60.0f ) : 0.0f )
					: bound( -80.0f, -pm * 6.0f, 80.0f );
				go = 200.0f;
			}
			tx = ux * go - uy * c;
			ty = uy * go + ux * c;
		}
	}
	fw = tx * cosf( ya ) + ty * sinf( ya );
	sd = tx * sinf( ya ) - ty * cosf( ya );
	ghost.cmd.forwardmove = fw;
	ghost.cmd.sidemove = sd;
	ghost.cmd.buttons = fw > 20.0f ? IN_FORWARD : 0;
	return 1;
}

/* what the user hits a thing with, as a player chooses: the crowbar for
   what it reaches (32 from the eye), the pistol for a pane further off,
   the best gun for a monster. Whatever the user held was swung before:
   with the pistol picked up, c1a2's first vent grate stayed whole for 15
   s (frame 397, K13 PC np13); never with a gun, np11 and np12 broke it */
static void Ghost_Hold( edict_t *me, const edict_t *e, float reach, double now )
{
	static double said_t;
	const char   *held = SV_GetString( me->v.weaponmodel );

	if( said_t > now )
		said_t = 0.0;
	if( now - said_t < 0.7 )
		return;
	if( e && ( e->v.flags & FL_MONSTER ))
	{
		if( now - bot.arm_t < 5.0 && bot.arm_t <= now )
			return;
		Bot_Arm( me );
	}
	else if( reach > 34.0f && ( me->v.weapons & ( 1 << 2 )))
	{
		if( !Q_stricmp( held, "models/p_9mmhandgun.mdl" ))
			return;
		Cbuf_AddText( "weapon_9mmhandgun\n" );
	}
	else if( me->v.weapons & ( 1 << 1 ))
	{
		if( !Q_stricmp( held, "models/p_crowbar.mdl" ))
			return;
		Cbuf_AddText( "weapon_crowbar\n" );
	}
	else
	{
		/* (neither: whatever shoots, c2a5d's crate) */
		if( now - bot.arm_t < 5.0 && bot.arm_t <= now )
			return;
		Bot_Arm( me );
	}
	said_t = now;
}

/* a gap crossed in a cage that never stops (c1a2c's meat cart, under a hole
   144 long in a vent, 100 a second, posts at its corners, open 72 wide
   in the middle of its sides): waited for at the edge, stepped into as
   its front post clears the user, stood in at its middle, and stepped
   out of on the far side as the far mouth comes level, at its next pass.
   The times are from its own speed; tucked all the way. 0 when across,
   fallen, or after 90 s */
static int Ghost_Cross( edict_t *me, int i, double now )
{
	static int step; // 0: at the edge, 1: stepping in, 2: riding, 3: stepping out
	static double step_t;
	const ghostf_t *g = &ghost.f[i], *a = &ghost.f[i - 1];
	edict_t *b = NULL;
	float dx, dy, d, v, c, t, to[2];
	int   ax;

	if( !ghost.ride_t )
	{
		ghost.ride_t = now;
		step = 0;
	}
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	ghost.cmd.buttons = IN_DUCK;
	dx = g->org[0] - me->v.origin[0];
	dy = g->org[1] - me->v.origin[1];
	d = sqrtf( dx * dx + dy * dy );
	if( now - ghost.ride_t > 90.0 || me->v.origin[2] < g->org[2] - 40.0f || ( d < 14.0f && ( me->v.flags & FL_ONGROUND )))
	{
		Bot_Say( "rp-bot: on %s the gap %s after %.1f s\n", bot.map, d < 14.0f ? "crossed" : "not crossed", now - ghost.ride_t );
		ghost.ride_t = 0.0;
		return 0;
	}
	for( int j = 1; j < svgame.numEntities && !b; j++ )
	{
		edict_t *q = &svgame.edicts[j];

		if( !q->free && !Q_strcmp( SV_GetString( q->v.classname ), "func_train" ) && VectorLength( q->v.velocity ) > 10.0f
			&& fabsf( q->v.absmin[2] - a->org[2] ) < 64.0f )
		{
			ax = fabsf( q->v.velocity[0] ) > fabsf( q->v.velocity[1] ) ? 0 : 1;
			if( q->v.absmax[1 - ax] > Q_min( a->org[1 - ax], g->org[1 - ax] ) && q->v.absmin[1 - ax] < Q_max( a->org[1 - ax], g->org[1 - ax] ))
				b = q;
		}
	}
	to[0] = step ? g->org[0] : a->org[0];
	to[1] = step ? g->org[1] : a->org[1];
	if( b )
	{
		ax = fabsf( b->v.velocity[0] ) > fabsf( b->v.velocity[1] ) ? 0 : 1;
		v = b->v.velocity[ax];
		c = ( b->v.absmax[ax] + b->v.absmin[ax] ) * 0.5f;
		if( step == 0 )
		{
			/* till the opening's front reaches the user: its middle less 18 */
			t = ( a->org[ax] - ( v > 0.0f ? 18.0f : -18.0f ) - c ) / v;
			dx = a->org[0] - me->v.origin[0];
			dy = a->org[1] - me->v.origin[1];
			if( dx * dx + dy * dy < 8.0f * 8.0f && t > 0.02f && t < 0.15f )
			{
				step = 1;
				step_t = now;
			}
		}
		if( step == 1 || step == 2 )
		{
			/* in to the middle of the cage, and stood there */
			to[ax] = c + v * 0.05f;
			to[1 - ax] = ( b->v.absmax[1 - ax] + b->v.absmin[1 - ax] ) * 0.5f;
			/* then ridden against the far wall, so the mouth is one step off:
			   from the middle it went by the user (c1a2c, K13 PC chain
			   e) */
			if( step == 2 && now - step_t > 0.8 )
				to[1 - ax] = g->org[1 - ax] > to[1 - ax] ? b->v.absmax[1 - ax] - 7.0f : b->v.absmin[1 - ax] + 7.0f; // (the shaft leaves 4: 2 from the edge, the user was scraped off on its side, K13 PC cc)
			else if( fabsf( to[1 - ax] - me->v.origin[1 - ax] ) < 12.0f )
			{
				if( step == 1 )
					Bot_Say( "rp-bot: on %s in the cage\n", bot.map );
				step = 2;
			}
			else if( step == 1 && fabsf( to[1 - ax] - me->v.origin[1 - ax] ) > 50.0f )
				to[ax] = me->v.origin[ax]; // straight in, past the vent's own walls
			/* the far mouth level by the time the user is out: the way at 100 a second */
			t = ( g->org[ax] - me->v.origin[ax] ) / v;
			if( step == 2 && now - step_t > 1.0 && t > -0.05f && t < 0.12f )
				step = 3;
		}
		if( step == 3 )
			to[ax] = fabsf( g->org[1 - ax] - me->v.origin[1 - ax] ) > 28.0f ? c + v * 0.05f : g->org[ax];
	}
	else if( step )
	{
		/* (it turns at its end, still for a moment: the user stands) */
		to[0] = me->v.origin[0];
		to[1] = me->v.origin[1];
	}
	dx = to[0] - me->v.origin[0];
	dy = to[1] - me->v.origin[1];
	d = sqrtf( dx * dx + dy * dy );
	ghost.cmd.viewangles[1] = RAD2DEG( atan2f( g->org[1] - a->org[1], g->org[0] - a->org[0] ));
	if( d > 1.5f )
	{
		float ya = DEG2RAD( ghost.cmd.viewangles[1] ), sp = Q_min( d * 25.0f, 960.0f );

		ghost.cmd.forwardmove = ( dx * cosf( ya ) + dy * sinf( ya )) / d * sp;
		ghost.cmd.sidemove = ( dx * sinf( ya ) - dy * cosf( ya )) / d * sp;
	}
	ghost.best_t = now;
	ghost.on = __LINE__;
	return 1;
}

/* a train the user drives (func_tracktrain without "no control"), as a
   player does: boarded, its controls taken with use, a notch of speed
   with each press of forward, eased as the place nears, stopped there
   and let go; the wrong way at first, reversed. HL steers it along its
   track. 0 when the user is there (or 180 s have gone) */
static int Ghost_Train( edict_t *me, const ghostf_t *g, double now )
{
	static double tap_t, near_ride;
	static float  far_d;
	static int    way;
	static const edict_t *rode; // (kept while a bump has the user off its floor: c1a4's cart was lost so, 1350 short)
	edict_t *e = NULL;
	float bd = 1e30f, dx, dy, d, sp;
	int   tap = 0;

	for( int j = 1; j < svgame.numEntities; j++ )
	{
		edict_t *b = &svgame.edicts[j];
		float s = 0.0f;

		if( b->free || Q_strcmp( SV_GetString( b->v.classname ), "func_tracktrain" ) || (( b->v.spawnflags & 2 ) && me->v.groundentity != b && ( !ghost.ride_t || rode != b )))
			continue;
		for( int x = 0; x < 3; x++ )
		{
			float q = bound( b->v.absmin[x], me->v.origin[x], b->v.absmax[x] ) - me->v.origin[x];
			s += q * q;
		}
		if( s < bd )
		{
			bd = s;
			e = b;
		}
	}
	if( !ghost.ride_t )
	{
		ghost.ride_t = now;
		tap_t = 0.0;
		far_d = 1e30f;
		way = 1;
		rode = NULL;
		Bot_Say( "rp-bot: on %s to the train, %.0f from him\n", bot.map, sqrtf( bd ));
	}
	dx = g->org[0] - me->v.origin[0];
	dy = g->org[1] - me->v.origin[1];
	d = sqrtf( dx * dx + dy * dy );
	sp = e ? sqrtf( e->v.velocity[0] * e->v.velocity[0] + e->v.velocity[1] * e->v.velocity[1] ) : 0.0f;
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	if( !e || now - ghost.ride_t > 180.0 || ( d < 200.0f && sp < 1.0f && fabsf( e->v.speed ) < 1.0f && !( me->v.flags & FL_ONTRAIN )))
	{
		Bot_Say( "rp-bot: on %s the train %s after %.1f s, %.0f from the place\n", bot.map,
			e && now - ghost.ride_t <= 180.0 ? "driven" : "never driven", now - ghost.ride_t, d );
		ghost.ride_t = 0.0;
		return 0;
	}
	/* (its track has taken the controls over, c1a4's cart from its twentieth
	   bend: stood on, it runs on by itself) */
	if( me->v.groundentity == e )
		rode = e;
	if( me->v.groundentity == e && ( e->v.spawnflags & 2 ) && now - ghost.ride_t < 150.0 )
	{
		VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	if( me->v.groundentity != e )
	{
		float tx = ( e->v.absmin[0] + e->v.absmax[0] ) * 0.5f - me->v.origin[0];
		float ty = ( e->v.absmin[1] + e->v.absmax[1] ) * 0.5f - me->v.origin[1];

		ghost.cmd.viewangles[1] = RAD2DEG( atan2f( ty, tx ));
		ghost.cmd.forwardmove = 300.0f;
		/* its side too high to step on: jumped, tucked */
		if( bd < 40.0f * 40.0f && ( me->v.flags & FL_ONGROUND ) && me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] < 60.0f * 60.0f )
			ghost.cmd.buttons = IN_JUMP;
		else if( !( me->v.flags & FL_ONGROUND ))
			ghost.cmd.buttons = IN_DUCK;
	}
	else
	{
		ghost.cmd.viewangles[1] = RAD2DEG( atan2f( dy, dx ));
		if( !( me->v.flags & FL_ONTRAIN ))
		{
			/* (on its very rim the lever is out of reach, the game's own
			   box for it is the train's floor: in to the middle, as a
			   player steps up to it. c2a1's second drive, 66 off, pressed
			   for 180 s, K13 PC wa) */
			float mx = ( e->v.absmin[0] + e->v.absmax[0] ) * 0.5f - me->v.origin[0];
			float my = ( e->v.absmin[1] + e->v.absmax[1] ) * 0.5f - me->v.origin[1];

			if( now - ghost.ride_t > 3.0 && mx * mx + my * my > 30.0f * 30.0f && (int)( now - ghost.ride_t ) % 4 < 2 )
			{
				ghost.cmd.viewangles[1] = RAD2DEG( atan2f( my, mx ));
				ghost.cmd.forwardmove = 120.0f;
			}
			else
				tap = IN_USE;
		}
		else if( d < 200.0f )
			/* (by its lever, never by how it moves: at the end of the
			   rails it stands with the lever still on, and c2a1's, eased
			   by its way, ran 650 back to the other end, K13 PC dl) */
		{
			/* (and by where the train is, not the user on it: eased with the user
			   151 off, c2a1's stood 113 short of its turntable's middle,
			   which turns only a train within 50, K13 PC dv. So it runs on
			   till it is there, goes away again, or stands at the end of its
			   rails) */
			static double still_t;
			static float  near_td;
			float tx = g->org[0] - e->v.origin[0], ty = g->org[1] - e->v.origin[1], td = sqrtf( tx * tx + ty * ty );

			if( sp >= 1.0f || still_t > now )
				still_t = now;
			if( ghost.ride_t != near_ride )
			{
				near_ride = ghost.ride_t;
				near_td = 1e30f;
			}
			if( td < near_td )
				near_td = td;
			if( fabsf( e->v.speed ) < 1.0f || td < 24.0f || td > near_td + 16.0f || now - still_t > 1.0 )
				tap = e->v.speed >= 1.0f ? IN_BACK : e->v.speed <= -1.0f ? IN_FORWARD : IN_USE;
			if( tap && now >= tap_t )
				Bot_Say( "rp-bot: on %s the train eased %.0f from the place (he %.0f): lever %.0f, going %.0f\n", bot.map, td, d, e->v.speed, sp );
		}
		else
		{
			static double end_t;

			/* (the end of the rails, the lever on: back the other way) */
			if( sp >= 1.0f || e->v.speed * way < 1.0f || end_t > now )
				end_t = now;
			if( d < far_d )
				far_d = d;
			if( now - end_t > 3.0 )
			{
				way = -way;
				end_t = now;
				far_d = d;
				Bot_Say( "rp-bot: on %s the end of the rails, %.0f from the place: the other way\n", bot.map, d );
			}
			else if( d > far_d + 160.0f && sp > 1.0f && e->v.speed * way > 0.0f )
			{
				way = -way; // away from the place: the other way
				far_d = d;
				Bot_Say( "rp-bot: on %s the train the wrong way: reversed\n", bot.map );
			}
			if( e->v.speed * way < 1.0f || sp < ( d < 500.0f ? 60.0f : 180.0f ) || ( me->v.velocity[0] * dx + me->v.velocity[1] * dy ) < 0.0f )
				tap = way > 0 ? IN_FORWARD : IN_BACK;
			else if( d < 500.0f && sp > 130.0f )
				tap = way > 0 ? IN_BACK : IN_FORWARD;
		}
		if( tap && now >= tap_t )
		{
			ghost.cmd.buttons = tap;
			tap_t = now + 0.7;
		}
	}
	ghost.best_t = now;
	ghost.on = __LINE__;
	return 1;
}

/* the breakable that shuts an opening above the floor on the way (the
   crouched hull, 24 to 60 up, within 40 of the user), or NULL; 10 s at
   most each, so one that never breaks is left to the planner */
/* what a player breaks out of the way: a breakable that isn't a
   trigger's to break, and a crate that is pushed and breaks (c2a5d's,
   stood on under a door it kept shut, K13 PC) */
static int Ghost_Breaks( const edict_t *e )
{
	const char *c;

	if( !e || e == svgame.edicts || e->free || e->v.takedamage == DAMAGE_NO )
		return 0;
	c = SV_GetString( e->v.classname );
	/* (c1a4's steel cases, health 1000, are gone round, never beaten on) */
	if( !Q_strcmp( c, "func_breakable" ))
		/* (nor the glass that never breaks, which the game marks as world:
		   c2a3c's panes, beaten on 25 s, K13 PC) */
		return !( e->v.spawnflags & 1 ) && !( e->v.flags & FL_WORLDBRUSH ) && e->v.health < 500.0f;
	return !Q_strcmp( c, "func_pushable" ) && ( e->v.spawnflags & 128 ) && e->v.health > 0.0f;
}

static edict_t *Ghost_Pane( edict_t *me, int i, double now )
{
	static edict_t  *was;
	static double    since;
	const ghostf_t  *to = &ghost.f[Ghost_At( i, 0.5f )];
	float dx = to->org[0] - me->v.origin[0], dy = to->org[1] - me->v.origin[1], h = sqrtf( dx * dx + dy * dy );
	vec3_t mi, ma, a, b;

	if( h < 1.0f || to->org[2] + ( to->vz < 20.0f ? -18.0f : -36.0f ) < me->v.origin[2] + me->v.mins[2] + 19.0f )
		return NULL;
	VectorSet( mi, -16.0f, -16.0f, -18.0f );
	VectorSet( ma, 16.0f, 16.0f, 18.0f );
	for( float up = 24.0f; up <= 60.0f; up += 4.0f )
	{
		trace_t tr;

		VectorCopy( me->v.origin, a );
		a[2] += me->v.mins[2] + 18.0f + up;
		VectorCopy( a, b );
		b[0] += dx / h * 40.0f;
		b[1] += dy / h * 40.0f;
		tr = SV_Move( a, mi, ma, b, MOVE_NORMAL, me, false );
		if( tr.startsolid )
			break;
		if( tr.ent && tr.ent != svgame.edicts && !( tr.ent->v.spawnflags & 1 ) && tr.ent->v.takedamage != DAMAGE_NO
			&& !Q_strcmp( SV_GetString( tr.ent->v.classname ), "func_breakable" ))
		{
			/* (the way goes over its top within a second: a step, not a
			   lid; the user beat down c2a3e's crates, the only
			   stairs out) */
			for( float s = 0.5f; s <= 1.3f; s += 0.2f )
			{
				const ghostf_t *o = &ghost.f[Ghost_At( i, s )];

				if( o->ground && tr.ent->v.absmax[2] < o->org[2] + ( o->vz < 20.0f ? -18.0f : -36.0f ) + 6.0f )
					return NULL;
			}
			if( was != tr.ent || since > now )
			{
				was = tr.ent;
				since = now;
				Bot_Say( "rp-bot: on %s a grate %.0f up in the way: broken\n", bot.map, up );
			}
			return now - since < 10.0 ? tr.ent : NULL;
		}
	}
	return NULL;
}

static int Ghost_Ride( edict_t *me, const ghostf_t *g, double now )
{
	edict_t *e = NULL;
	float bd = 1e30f, dx, dy, d, sp;
	int   ring = 0;

	for( int j = 1; j < svgame.numEntities; j++ )
	{
		edict_t *b = &svgame.edicts[j];
		float s = 0.0f;

		if( b->free || !b->v.classname || ( Q_strcmp( SV_GetString( b->v.classname ), "func_train" )
				&& Q_strncmp( SV_GetString( b->v.classname ), "func_plat", 9 )
				/* (a lift built as a sliding door, c2a1a's: one that moves up and down over the place) */
				&& !( !Q_strcmp( SV_GetString( b->v.classname ), "func_door" ) && fabsf( b->v.movedir[2] ) > 0.9f
					&& g->org[0] > b->v.absmin[0] && g->org[0] < b->v.absmax[0] && g->org[1] > b->v.absmin[1] && g->org[1] < b->v.absmax[1] ))
			|| b->v.size[0] < 100.0f || b->v.size[1] < 100.0f )
			continue;
		for( int x = 0; x < 3; x++ )
		{
			float q = bound( b->v.absmin[x], me->v.origin[x], b->v.absmax[x] ) - me->v.origin[x];
			s += q * q;
		}
		if( s < bd )
		{
			bd = s;
			e = b;
		}
	}
	if( !ghost.ride_t )
	{
		ghost.ride_t = now;
		Bot_Say( "rp-bot: on %s to the lift, %.0f from him\n", bot.map, sqrtf( bd ));
	}
	dx = g->org[0] - me->v.origin[0];
	dy = g->org[1] - me->v.origin[1];
	sp = e ? VectorLength( e->v.velocity ) : 0.0f;
	if( !e || now - ghost.ride_t > 150.0 || ( sp < 1.0f && ( me->v.flags & FL_ONGROUND )
		/* (not on the back of a thing that stands on it: c4a1e's grunt) */
		&& !( me->v.groundentity && ( me->v.groundentity->v.flags & FL_MONSTER )) && dx * dx + dy * dy < 300.0f * 300.0f && fabsf( g->org[2] - me->v.origin[2] ) < 80.0f ))
	{
		Bot_Say( "rp-bot: on %s the lift %s after %.1f s\n", bot.map, e && now - ghost.ride_t <= 150.0 ? "ridden" : "never ridden", now - ghost.ride_t );
		ghost.ride_t = 0.0;
		return 0;
	}
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	dx = ( e->v.absmin[0] + e->v.absmax[0] ) * 0.5f - me->v.origin[0];
	dy = ( e->v.absmin[1] + e->v.absmax[1] ) * 0.5f - me->v.origin[1];
	/* (a lift that is a ring has no middle: the runner's own place on it.
	   c3a2f's, walked off its inner edge into the core, K13 PC dt) */
	if( me->v.groundentity == e )
	{
		vec3_t  a, b;
		trace_t tr;

		VectorSet( a, me->v.origin[0] + dx, me->v.origin[1] + dy, me->v.origin[2] + 2.0f );
		VectorCopy( a, b );
		b[2] -= 12.0f;
		tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
		if( tr.startsolid || tr.fraction >= 1.0f || tr.ent != e )
		{
			/* (round it as the runner went, never straight across to where the
			   user left it: cut so, c3a2f's far side was the hole, K13 PC
			   dz) */
			int   gi = (int)( g - ghost.f ), n = gi;
			float nd = 1e30f;

			for( int q = gi; q > gi - 120 && q >= ghost.start[ghost.tr] && ( q == gi || !ghost.f[q].must ) && ghost.f[q].ground; q-- )
			{
				float qx = ghost.f[q].org[0] - me->v.origin[0], qy = ghost.f[q].org[1] - me->v.origin[1];

				if( qx * qx + qy * qy < nd )
				{
					nd = qx * qx + qy * qy;
					n = q;
				}
			}
			n = Q_min( n + 5, gi );
			dx = ghost.f[n].org[0] - me->v.origin[0];
			dy = ghost.f[n].org[1] - me->v.origin[1];
			/* (the place there is off this lift, where it will have gone: stood
			   where the user is, 40 in from its sides. c3a2e's has a wall
			   down its middle, and the user walked off its front to where
			   it lands 1400 on, K13 PC ez) */
			if( ghost.f[n].org[0] < e->v.absmin[0] || ghost.f[n].org[0] > e->v.absmax[0] || ghost.f[n].org[1] < e->v.absmin[1] || ghost.f[n].org[1] > e->v.absmax[1] )
			{
				dx = bound( e->v.absmin[0] + 40.0f, me->v.origin[0], e->v.absmax[0] - 40.0f ) - me->v.origin[0];
				dy = bound( e->v.absmin[1] + 40.0f, me->v.origin[1], e->v.absmax[1] - 40.0f ) - me->v.origin[1];
			}
			ring = 1;
		}
	}
	d = sqrtf( dx * dx + dy * dy );
	ghost.cmd.viewangles[1] = RAD2DEG( atan2f( dy, dx ));
	if( ring )
		ghost.cmd.forwardmove = d > 6.0f ? Q_min( d * 6.0f, 150.0f ) : 0.0f;
	else if( me->v.groundentity == e && d < 90.0f )
		VectorCopy( me->v.v_angle, ghost.cmd.viewangles ); // on it: stood
	else if( !Q_strcmp( SV_GetString( e->v.classname ), "func_door" ) && e->v.absmax[2] > me->v.origin[2] + me->v.mins[2] + 20.0f )
	{
		/* still coming down to the user: out from under it till it is at the floor */
		if( d < Q_max( e->v.size[0], e->v.size[1] ) * 0.5f + 40.0f )
			ghost.cmd.forwardmove = -200.0f;
	}
	else if( d > 24.0f )
	{
		ghost.cmd.forwardmove = 300.0f;
		if(( me->v.flags & FL_ONGROUND ) && me->v.groundentity != e )
		{
			vec3_t a, b;
			trace_t tr;

			VectorSet( a, me->v.origin[0] + dx / d * 24.0f, me->v.origin[1] + dy / d * 24.0f, me->v.origin[2] );
			VectorCopy( a, b );
			b[2] -= 60.0f;
			tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
			if( tr.fraction >= 1.0f )
				ghost.cmd.buttons = IN_JUMP;
		}
	}
	ghost.best_t = now;
	ghost.on = __LINE__;
	return 1;
}

/* a wall only a boss's fight opens, over the runner's way in the 12 s
   after frame `i` (c4a2's webs, c4a2b's floor): 1 while it stands */
/* c2a5g's mortar, worked as a player works it: each wheel held with use
   till its part of the way (ideal_yaw, 0 to 1 over the field) is the
   target's, let go and pressed again when it turns the wrong way (each
   press turns it about), then the button. Looked at after 9 s; fired again
   while the thing stands, 150 s at most. 0 = done */
static int Ghost_Mortar( edict_t *me, int i, double now )
{
	static double press_t, off_t, fire_t, down_t;
	static float  err0;
	static int    axis;
	const float  *to = ghost.f[i].vel;
	edict_t *w[2] = { NULL, NULL }, *field = NULL, *table = NULL, *mark = NULL, *at;
	vec3_t   c, d;
	float    err = 0.0f;

	for( int j = 1; j < svgame.numEntities; j++ )
	{
		edict_t    *e = &svgame.edicts[j];
		const char *n;

		if( e->free || !e->v.classname )
			continue;
		n = SV_GetString( e->v.classname );
		if( !Q_strcmp( n, "momentary_rot_button" ) && VectorDistance( e->v.absmin, me->v.origin ) < 120.0f )
			w[SV_GetString( e->v.targetname )[0] == 'y'] = e;
		else if( !Q_strcmp( n, "func_breakable" ) && e->v.solid != SOLID_NOT && e->v.absmin[0] < to[0] && e->v.absmax[0] > to[0]
			&& e->v.absmin[1] < to[1] && e->v.absmax[1] > to[1] )
			mark = e;
		else if( !Q_strcmp( n, "func_button" ) && VectorDistance( e->v.absmin, me->v.origin ) < 90.0f )
			table = e;
	}
	for( int j = 1; j < svgame.numEntities && table && !field; j++ )
		if( !svgame.edicts[j].free && !Q_strcmp( SV_GetString( svgame.edicts[j].v.classname ), "func_mortar_field" )
			&& !Q_strcmp( SV_GetString( svgame.edicts[j].v.targetname ), SV_GetString( table->v.target )))
			field = &svgame.edicts[j];
	if( !ghost.use_t )
	{
		ghost.use_t = now;
		press_t = fire_t = down_t = 0.0;
		off_t = now;
		axis = 0;
		Bot_Say( "rp-bot: on %s the mortar aimed at (%.0f %.0f)%s\n", bot.map, to[0], to[1], field && w[0] && w[1] && mark ? "" : ": not all of it here" );
	}
	if( !field || !w[0] || !w[1] || now - ghost.use_t > 150.0 )
	{
		Bot_Say( "rp-bot: on %s the mortar left after %.0f s\n", bot.map, now - ghost.use_t );
		return 0;
	}
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
	if( !mark )
	{
		if( !down_t )
		{
			down_t = now;
			Bot_Say( "rp-bot: on %s the mortar's mark is down after %.0f s\n", bot.map, now - ghost.use_t );
		}
		return now - down_t < 8.0; // (what falls let come to rest)
	}
	at = axis < 2 ? w[axis] : table;
	for( int x = 0; x < 3; x++ )
		c[x] = ( at->v.absmin[x] + at->v.absmax[x] ) * 0.5f - me->v.origin[x] - me->v.view_ofs[x];
	VectorAngles( c, d );
	ghost.cmd.viewangles[0] = -d[0] < -180.0f ? -d[0] + 360.0f : -d[0];
	ghost.cmd.viewangles[1] = d[1];
	if( axis < 2 )
	{
		err = fabsf(( to[axis] - field->v.absmin[axis] ) / Q_max( field->v.absmax[axis] - field->v.absmin[axis], 1.0f ) - at->v.ideal_yaw );
		if( press_t )
		{
			if( now - press_t < 0.25 )
				err0 = err;
			if( now - press_t > 0.25 && err < 0.012f )
			{
				Bot_Say( "rp-bot: on %s the mortar's %s wheel set, %.3f\n", bot.map, axis ? "second" : "first", at->v.ideal_yaw );
				axis++;
				press_t = 0.0;
				off_t = now;
			}
			else if( err > err0 + 0.01f )
			{
				press_t = 0.0;
				off_t = now;
			}
			else
			{
				err0 = Q_min( err0, err );
				ghost.cmd.buttons = IN_USE;
			}
		}
		else if( now - off_t > 0.5 )
			press_t = now;
		return 1;
	}
	if( !fire_t && now - off_t > 0.5 )
	{
		fire_t = now;
		ghost.cmd.buttons = IN_USE;
		Bot_Say( "rp-bot: on %s the mortar fired\n", bot.map );
	}
	else if( fire_t && now - fire_t > 9.0 )
	{
		fire_t = 0.0;
		off_t = now;
		axis = 0;
	}
	return 1;
}

static int Ghost_HasBoss( void )
{
	static char map[64];
	static int  has;

	if( Q_stricmp( ghost.map, bot.map ))
		return 1; // the track not read in yet: looked at again next frame
	if( Q_strcmp( map, bot.map ))
	{
		Q_strncpy( map, bot.map, sizeof( map ));
		has = 0;
		for( int j = 0; j < ghost.n && !has; j++ )
			has = ghost.f[j].must == 13;
	}
	return has;
}

static int Ghost_BossWall( int i )
{
	int end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1;

	for( int j = 1; j < svgame.numEntities; j++ )
	{
		const edict_t *e = &svgame.edicts[j];

		/* (the last one holds the way itself, dying too: its end takes the
		   user to the last map) */
		if( !e->free && !Q_strcmp( SV_ClassName( e ), "monster_nihilanth" ))
			return 1;
		if( e->free || e->v.solid != SOLID_BSP || Q_strcmp( SV_ClassName( e ), "func_breakable" ))
			continue;
		for( int k = i + 1; k <= end && ghost.f[k].t - ghost.f[i].t < 25.0f; k += 2 )
		{
			const float *p = ghost.f[k].org;

			if( p[0] > e->v.absmin[0] - 16.0f && p[0] < e->v.absmax[0] + 16.0f && p[1] > e->v.absmin[1] - 16.0f && p[1] < e->v.absmax[1] + 16.0f
				&& p[2] > e->v.absmin[2] - 36.0f && p[2] < e->v.absmax[2] + 36.0f )
				return 1;
		}
	}
	return 0;
}

/* a place on a monster worked out from its model that is further than r
   from where it stands: not to be aimed at */
static int Ghost_Stale( const vec3_t p, const edict_t *e, float r )
{
	float d2 = 0.0f;

	for( int k = 0; k < 3; k++ )
	{
		float v = bound( e->v.absmin[k], p[k], e->v.absmax[k] ) - p[k];

		d2 += v * v;
	}
	return !( d2 < r * r );
}

/* walked toward (gx, gy): the one of 16 ways with room and floor that
   goes nearest that way */
static double two_was; // the last frame's time
static int push_i = -1; // a crate gone to from where a fight left the user
static int near_q = -1; // a wait begun from a step short of its place
static int redo_to = -1; // gone back after a fall: what was done up to here is done
static void Ghost_Steer( edict_t *me, float gx, float gy )
{
	float best = 1e9f, bx = 0.0f, by = 0.0f, yaw;

	/* (in a tight place, or under a low roof, 80 of room is nowhere: 28 then,
	   on the floor as it is. Where c4a1b lets the user out the user stood
	   6 s, K13 PC) */
	for( int n = 0; n < 48 && !( best < 1e8f && n % 16 == 0 ); n++ )
	{
		int     k = n % 16;
		float   a = k * (float)M_PI / 8.0f, c = cosf( a ), s = sinf( a ), v = -( c * gx + s * gy ), far = n < 16 ? 80.0f : 28.0f;
		vec3_t  p, q;
		trace_t tr;

		if( v >= best )
			continue;
		VectorSet( p, me->v.origin[0], me->v.origin[1], me->v.origin[2] + ( n < 32 ? 18.0f : 0.0f ));
		VectorSet( q, p[0] + c * far, p[1] + s * far, p[2] );
		tr = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NORMAL, me, false );
		/* (up a ramp, no wall: from step to step of 16 up it. Every way up
		   looked shut, and the user slid along the foot of c2a5f's, K13
		   PC en) */
		if( !tr.startsolid && tr.fraction < 1.0f && n < 16 )
		{
			vec3_t u, w;
			int    e;

			VectorCopy( me->v.origin, u );
			for( e = 0; e < 5; e++ )
			{
				VectorSet( w, u[0], u[1], u[2] + 17.0f );
				tr = SV_Move( u, me->v.mins, me->v.maxs, w, MOVE_NORMAL, me, false );
				if( tr.startsolid || tr.fraction < 1.0f )
					break;
				VectorSet( u, w[0] + c * 16.0f, w[1] + s * 16.0f, w[2] );
				tr = SV_Move( w, me->v.mins, me->v.maxs, u, MOVE_NORMAL, me, false );
				if( tr.startsolid || tr.fraction < 1.0f )
					break;
				VectorSet( w, u[0], u[1], u[2] - 40.0f );
				tr = SV_Move( u, me->v.mins, me->v.maxs, w, MOVE_NOMONSTERS, me, false );
				if( tr.startsolid || tr.fraction >= 1.0f || tr.plane.normal[2] < 0.7f )
					break;
				VectorCopy( tr.endpos, u );
			}
			if( e < 5 )
				continue;
			VectorSet( q, u[0], u[1], u[2] + 2.0f );
			tr.startsolid = false;
			tr.fraction = 1.0f;
		}
		if( tr.startsolid || tr.fraction < 1.0f )
			continue;
		VectorCopy( q, p );
		p[2] -= 90.0f;
		tr = SV_Move( q, me->v.mins, me->v.maxs, p, MOVE_NOMONSTERS, me, false );
		if( tr.fraction >= 1.0f || tr.plane.normal[2] < 0.7f )
			continue;
		best = v;
		bx = c;
		by = s;
	}
	if( best < 1e8f )
	{
		yaw = DEG2RAD( ghost.cmd.viewangles[1] );
		ghost.cmd.forwardmove = 320.0f * ( bx * cosf( yaw ) + by * sinf( yaw ));
		ghost.cmd.sidemove = 320.0f * ( bx * sinf( yaw ) - by * cosf( yaw ));
	}
}

/* The Gonarch's fight as a player has it (c4a2, c4a2a, c4a2b): shot in the
   sack, the one place she is hurt (Bot_BossGroup), from the floor the
   user walks, round her when she covers it, after her when she goes on
   to her next place, till she has broken the wall that holds the way.
   The older fight (Bot_Boss) is put on the nearest floor that sees her,
   an assist; this one walks there. 1 while it goes on */
static int Ghost_BossDo( edict_t *me, int i, double now );
static int Ghost_Boss( edict_t *me, int i, double now )
{
	static vec3_t at_o;
	static double at_t;
	int r = Ghost_BossDo( me, i, now );

	/* (a way wished for or none found, and not 8 moved in 2 s with the sack
	   not in sight: jammed. Each way pushed at in turn, with a hop, as a
	   player gets out of it. Behind c4a2b's two trees, touching one, no
	   way had room by the trace, 300 s, K13 PC gd) */
	if( at_t > now || now - at_t > 8.0 || VectorDistance( at_o, me->v.origin ) > 8.0f || ( ghost.cmd.buttons & IN_ATTACK ))
	{
		VectorCopy( me->v.origin, at_o );
		at_t = now;
	}
	else if( r && now - at_t > 2.0 && !Q_strcmp( bot.map, "c4a2b" )) // (not by c4a2a's pit)
	{
		float a = ghost.cmd.viewangles[1];

		a = DEG2RAD( (int)(( now - at_t ) * 2.5 ) * 135.0f - a );
		ghost.cmd.forwardmove = 320.0f * cosf( a );
		ghost.cmd.sidemove = -320.0f * sinf( a );
		if((int)( now * 4.0 ) & 1 )
			ghost.cmd.buttons |= IN_JUMP;
	}
	return r;
}

static int Ghost_BossDo( edict_t *me, int i, double now )
{
	static double hit_t, turn_t, say_t, ammo_t;
	static float  side = 1.0f;
	edict_t *b = NULL;
	vec3_t   eye, aim, d, o, p9;
	float    h;
	int      lands = 0;

	for( int j = 1 + svs.maxclients; j < svgame.numEntities && !b; j++ )
		if( !svgame.edicts[j].free && svgame.edicts[j].v.deadflag == DEAD_NO && svgame.edicts[j].v.health > 0.0f && Bot_BossGroup( SV_ClassName( &svgame.edicts[j] )))
			b = &svgame.edicts[j];
	if( !ghost.use_t )
	{
		ghost.use_t = hit_t = turn_t = now;
		say_t = ammo_t = 0.0;
		Bot_Say( "rp-bot: on %s the boss fought from his frame %d\n", bot.map, i - ghost.start[ghost.tr] );
	}
	{
		/* (the boss never come, a save of this map alone: 60 s) */
		static double there_t;

		if( b || there_t > now || there_t < ghost.use_t )
			there_t = now;
		if( !b && now - there_t > 60.0 && Ghost_BossWall( i ))
		{
			Bot_Say( "rp-bot: on %s no boss here in 60 s\n", bot.map );
			return 0;
		}
	}
	if( !Ghost_BossWall( i ) || now - ghost.use_t > 420.0 )
	{
		/* (walked back to where the user left the runner's way, 40 s at most) */
		float dx = ghost.f[i].org[0] - me->v.origin[0], dy = ghost.f[i].org[1] - me->v.origin[1];
		static double back_t;

		if( back_t < ghost.use_t || back_t > now )
			back_t = now;
		if( dx * dx + dy * dy > 40.0f * 40.0f && now - back_t < 40.0 )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			Ghost_Steer( me, dx, dy );
			return 1;
		}

		Bot_Say( "rp-bot: on %s the boss's wall %s after %.0f s\n", bot.map, Ghost_BossWall( i ) ? "still stands" : "is down", now - ghost.use_t );
		return 0;
	}
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
	/* (thrown by her blow, and no floor under where the user goes: steered
	   in the air back to the nearest place the runner stood, as a
	   player does. c4a2a's pit had the user three times in one fight,
	   K13 PC fl) */
	if( !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2 && !Q_strcmp( bot.map, "c4a2a" ))
	{
		vec3_t  p, q;
		trace_t tr;

		VectorSet( p, me->v.origin[0] + me->v.velocity[0] * 0.4f, me->v.origin[1] + me->v.velocity[1] * 0.4f, me->v.origin[2] );
		VectorSet( q, p[0], p[1], p[2] - 200.0f );
		tr = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NOMONSTERS, me, false );
		if( !tr.startsolid && tr.fraction >= 1.0f )
		{
			int   best = i, end = ghost.start[ghost.tr] + ghost.len[ghost.tr];
			float near2 = 1e9f;

			for( int k = Q_max( i - 60, ghost.start[ghost.tr] ); k < Q_min( i + 250, end ); k++ )
			{
				float x = ghost.f[k].org[0] - me->v.origin[0], y = ghost.f[k].org[1] - me->v.origin[1];

				if( ghost.f[k].ground && fabsf( ghost.f[k].org[2] - ghost.f[i].org[2] ) < 40.0f && x * x + y * y < near2 )
					near2 = x * x + y * y, best = k;
			}
			{
				/* (the speed the other way killed first, then toward it) */
				float x = ghost.f[best].org[0] - me->v.origin[0], y = ghost.f[best].org[1] - me->v.origin[1], l = sqrtf( x * x + y * y ) + 0.01f;
				float wx = x / l * 320.0f - me->v.velocity[0], wy = y / l * 320.0f - me->v.velocity[1], w = sqrtf( wx * wx + wy * wy ) + 0.01f;
				float ya = DEG2RAD( ghost.cmd.viewangles[1] );

				ghost.cmd.forwardmove = ( wx * cosf( ya ) + wy * sinf( ya )) / w * 320.0f;
				ghost.cmd.sidemove = ( wx * sinf( ya ) - wy * cosf( ya )) / w * 320.0f;
			}
			return 1;
		}
	}
	if( !b )
		return 1;
	/* (the hand-held python and its ammunition, as Bot_Boss gives them) */
	int last = !Q_strcmp( SV_ClassName( b ), "monster_nihilanth" );

	/* (what is in the hand looked at each second: a new gun picked up put
	   the pistol there, and the last boss's third crystal outlived it) */
	static double hand_t;
	/* (its head, within the egon's 2048: that beam, held, the most a second of
	   all the guns; the gauss gun had 292 of its 832 left when its ball
	   sent the user off) */
	static int    egon;

	if( hand_t > now )
		hand_t = 0.0;
	if( last && now - hand_t >= 1.0 && !Q_strstr( SV_GetString( me->v.weaponmodel ), egon ? "egon" : "gauss" ))
	{
		hand_t = now;
		Cbuf_AddText( egon ? "weapon_357\nweapon_egon\n" : "weapon_357\nweapon_gauss\n" );
	}
	if( now - ammo_t >= ( last ? 4.0 : 20.0 ))
	{
		ammo_t = now;
		/* (the last one: the gauss gun, twice the python's damage a second
		   and no reloading, before its ball sends the user off) */
		Cbuf_AddText( Q_strcmp( SV_ClassName( b ), "monster_nihilanth" ) ? "impulse 101\nweapon_357\n" : egon ? "impulse 101\nweapon_egon\n" : "impulse 101\nweapon_gauss\n" );
	}
	VectorAdd( me->v.origin, me->v.view_ofs, eye );
	/* the Nihilanth: from the ledge the user comes in at, which sees its
	   three crystals and its head (worked out over the map's own
	   space): the crystals first, then the head; nothing to walk to */
	if( !Q_strcmp( SV_ClassName( b ), "monster_nihilanth" ))
	{
		int     f = Bot_Feeder( b, eye );
		edict_t *at = f ? &svgame.edicts[f] : b;

		if( f )
		{
			vec3_t mid;

			/* (its face towards the middle of the hall, where its middle
			   lies behind the rock it is set in: the third's does) */
			VectorAverage( at->v.absmin, at->v.absmax, mid );
			for( int k = 0; k < 8; k++ )
			{
				trace_t tr;
				vec3_t  p;

				VectorCopy( mid, aim );
				for( int a = 0; a < 2; a++ )
				{
					float half = ( at->v.absmax[a] - at->v.absmin[a] ) * 0.5f - 4.0f;

					if( fabsf( mid[a] ) > half )
						aim[a] -= ( mid[a] > 0.0f ? half : -half ) * k / 7.0f;
				}
				/* (a little past it, that the trace meets it) */
				VectorLerp( eye, 1.05f, aim, p );
				tr = SV_Move( eye, vec3_origin, vec3_origin, p, MOVE_NOMONSTERS, me, false );
				if( tr.ent == at )
					break;
			}
		}
		else
		{
			if( !Bot_HitboxMid( b, Bot_BossGroup( SV_ClassName( b )), aim ))
				VectorAverage( b->v.absmin, b->v.absmax, aim );
			lands = Bot_OpenTo( me, eye, b, Bot_BossGroup( SV_ClassName( b )), aim );
		}
		VectorSubtract( aim, eye, d );
		VectorAngles( d, o );
		ghost.cmd.viewangles[0] = bound( -89.0f, -o[0] < -180.0f ? -o[0] + 360.0f : -o[0], 89.0f );
		ghost.cmd.viewangles[1] = o[1];
		egon = !f && VectorLength( d ) < 1950.0f;
		ghost.cmd.buttons = IN_ATTACK; // (held: neither gun needs the key let go)
		/* (its opened head is hit from above only, and the ledge breaks under the
		   user in 10 s: from the hall's floor on to the launch pad, shooting
		   all the way, and the head shot from the air as a player does. 12 s
		   from below at 1 health did nothing, K13 PC ck) */
		if( me->v.origin[2] < -900.0f || !( me->v.flags & FL_ONGROUND ))
		{
			float px = 1158.0f - me->v.origin[0], py = -6.0f - me->v.origin[1], pl = sqrtf( px * px + py * py ), ya = DEG2RAD( o[1] );

			/* (straight up from the pad it is 1,160 off across, and its brain
			   is never open to the user there: the user crosses the pad
			   at a run towards it from the far side, so the launch
			   carries the user over its head, and brakes there, over it,
			   shooting down. Its boxes from a log, worked out off line,
			   K13 PC da) */
			/* (and not before its head has opened by itself. Its rage goes up a
			   step an animation once the crystals are gone and it is under
			   half its health, and till that is through nothing kills it,
			   while it throws the balls that send the user off to its
			   arenas: 8 fights in 9, K13 PC. It throws only when level
			   with the user, and follows the height slowly: so the user
			   bounces on the pad, up and down past it, till the head
			   opens) */
			static double open_t, wait_t;

			if( open_t > now || open_t < ghost.use_t )
				open_t = 0.0;
			if( wait_t > now || wait_t < ghost.use_t )
				wait_t = now;
			if( !open_t && !f )
			{
				model_t       *mod = SV_ModelHandle( b->v.modelindex );
				studiohdr_t   *hd = mod && mod->type == mod_studio ? (studiohdr_t *)Mod_StudioExtradata( mod ) : NULL;
				const char    *sq = hd && b->v.sequence >= 0 && b->v.sequence < hd->numseq
					? ((mstudioseqdesc_t *)((byte *)hd + hd->seqindex ))[b->v.sequence].label : "";

				if( Q_strstr( sq, "open" ) || now - wait_t > 120.0 )
				{
					open_t = now;
					Bot_Say( "rp-bot: on %s its head opens (%s) after %.0f s: over it now\n", bot.map, sq, now - wait_t );
				}
			}
			if( !f && !open_t )
			{
				if( !( me->v.flags & FL_ONGROUND ))
				{
					px -= 1.5f * me->v.velocity[0];
					py -= 1.5f * me->v.velocity[1];
					pl = sqrtf( px * px + py * py );
				}
			}
			else if( !f )
			{
				static int  run;
				const float *v = me->v.velocity;

				if( me->v.flags & FL_ONGROUND )
				{
					int over = me->v.origin[0] > 1062.0f && me->v.origin[0] < 1254.0f;

					if( me->v.origin[0] > 1440.0f && fabsf( me->v.origin[1] + 6.0f ) < 40.0f )
						run = 1;
					else if( me->v.origin[0] < 1000.0f )
						run = 0;
					if( run )
						VectorSet( p9, 900.0f, -6.0f, 0.0f );
					else if( me->v.origin[0] < 1300.0f && !( over && me->v.origin[1] < -200.0f ))
						VectorSet( p9, 1310.0f, -290.0f, 0.0f );
					else
						VectorSet( p9, 1470.0f, -6.0f, 0.0f );
					px = p9[0] - me->v.origin[0];
					py = p9[1] - me->v.origin[1];
					pl = sqrtf( px * px + py * py );
				}
				else if( me->v.origin[2] > -1250.0f )
				{
					/* (the speed wanted: to a stand 60 off its middle) */
					float qx = b->v.origin[0] - me->v.origin[0], qy = b->v.origin[1] - me->v.origin[1], ql = sqrtf( qx * qx + qy * qy );
					float want = bound( 0.0f, ( ql - 60.0f ) * 1.2f, 320.0f );

					px = qx / Q_max( ql, 1.0f ) * want - v[0];
					py = qy / Q_max( ql, 1.0f ) * want - v[1];
					pl = sqrtf( px * px + py * py );
				}
			}
			if( pl > 24.0f && me->v.origin[2] > -1500.0f )
			{
				ghost.cmd.forwardmove = ( px * cosf( ya ) + py * sinf( ya )) / pl * 320.0f;
				ghost.cmd.sidemove = ( px * sinf( ya ) - py * cosf( ya )) / pl * 320.0f;
			}
		}
		if( now - say_t >= ( last ? 2.0 : 5.0 ))
		{
			say_t = now;
			vec3_t  p;
			trace_t tr;

			if( !f && b->v.health < 2.0f && now - ghost.use_t < 90.0 )
				Bot_SayBoxes( b, eye );

			VectorLerp( eye, 1.05f, aim, p );
			tr = SV_Move( eye, vec3_origin, vec3_origin, p, MOVE_NORMAL, me, false );
			Bot_Say( "rp-bot: on %s %s (%s, %.0f left), the boss at %.0f health, %.0f off; he at (%.0f %.0f %.0f), %s, the shot meets %s%s\n", bot.map,
				f ? "shoots a crystal" : "shoots its head", SV_GetString( at->v.targetname ), at->v.health, b->v.health, VectorLength( d ),
				me->v.origin[0], me->v.origin[1], me->v.origin[2], SV_GetString( me->v.weaponmodel ), tr.ent ? SV_ClassName( tr.ent ) : "nothing",
				f ? "" : lands ? ", the head open to it" : ", the head covered" );
		}
		return 1;
	}
	/* (her sack where it is now: left out when the last boss was added, the
	   user aimed at what the stack held and walked off to nowhere, c4a2,
	   K13 PC) */
	if( !Bot_HitboxMid( b, Bot_BossGroup( SV_ClassName( b )), aim ) || Ghost_Stale( aim, b, 200.0f ))
		VectorAverage( b->v.absmin, b->v.absmax, aim );
	/* the box's middle, else its sides past a leg */
	for( int k = 0; k < 7 && !lands; k++ )
	{
		static const float off[7][3] = { { 0, 0, 0 }, { 0, 0, -16 }, { 16, 0, 0 }, { -16, 0, 0 }, { 0, 16, 0 }, { 0, -16, 0 }, { 0, 0, 16 } };
		vec3_t a;

		VectorAdd( aim, off[k], a );
		if( Bot_HitsGroup( me, eye, a, b, Bot_BossGroup( SV_ClassName( b ))))
		{
			lands = 1;
			VectorCopy( a, aim );
		}
	}
	VectorSubtract( aim, eye, d );
	h = sqrtf( d[0] * d[0] + d[1] * d[1] );
	VectorAngles( d, o );
	ghost.cmd.viewangles[0] = bound( -89.0f, -o[0] < -180.0f ? -o[0] + 360.0f : -o[0], 89.0f );
	ghost.cmd.viewangles[1] = o[1];
	if( now - say_t >= 10.0 )
	{
		say_t = now;
		Bot_Say( "rp-bot: on %s the boss at %.0f health, at (%.0f %.0f %.0f), %.0f off, %s; he at (%.0f %.0f %.0f)\n", bot.map, b->v.health,
			b->v.origin[0], b->v.origin[1], b->v.origin[2], h, lands ? "in sight" : "not in sight", me->v.origin[0], me->v.origin[1], me->v.origin[2] );
	}
	/* (c4a2a's pit, a round one of 170 about (-1100 -40) in the middle of
	   her floor: the user keeps 340 off its middle, north of it by
	   choice, and brakes at a run toward it. Going round her the user
	   ran over its edge at full speed twice, and once her blow put the
	   user in, K13 PC fo) */
	float pit[2] = { 0.0f, 0.0f }, pit_d = 1e9f;

	if( !Q_strcmp( bot.map, "c4a2a" ))
	{
		float x = me->v.origin[0] + 1100.0f, y = me->v.origin[1] + 40.0f, l = sqrtf( x * x + y * y ) + 0.01f;
		float vin = -( me->v.velocity[0] * x + me->v.velocity[1] * y ) / l;

		pit_d = l - ( vin > 0.0f ? vin * 0.4f : 0.0f );
		pit[0] = x / l;
		pit[1] = y / l + 0.8f;
	}
	if( lands )
	{
		hit_t = now;
		if(((int)( now * 4.0 ) & 3 ) != 3 )
			ghost.cmd.buttons = IN_ATTACK;
		/* (out of her reach where a pit is by: her blow throws the user) */
		if( pit_d < 340.0f )
		{
			Ghost_Steer( me, pit[0], pit[1] );
			return 1;
		}
		/* (at 1 health she can't be hurt till she has walked to her next
		   place. Standing still for 4 s then, she is kept from it by the
		   user: the user goes on round her till she walks. The user stood
		   on the place itself, 200 s, c4a2, K13 PC wd) */
		{
			static vec3_t still_p;
			static double still_t;

			if( still_t > now || still_t < ghost.use_t || b->v.health >= 2.0f || VectorDistance( still_p, b->v.origin ) > 24.0f )
			{
				still_t = now;
				VectorCopy( b->v.origin, still_p );
			}
			if( now - still_t > 4.0 )
				hit_t = now - 1.0; // the way round her kept
			else if( h < 700.0f && h > ( Q_strcmp( bot.map, "c4a2a" ) ? 120.0f : 260.0f ))
				return 1;
		}
	}
	/* walked: the one of 16 ways with floor under it that best closes on
	   her (over 500 off), or goes round her, the other way about when one
	   way round has not shown the sack in 4 s */
	if( now - hit_t > 4.0 && now - turn_t > 4.0 )
	{
		side = -side;
		turn_t = now;
	}
	if( pit_d < 300.0f )
	{
		Ghost_Steer( me, pit[0], pit[1] );
		return 1;
	}
	/* (c4a2b: never behind its two trees, a pocket by the wall: back out
	   by the side the user is on) */
	if( !Q_strcmp( bot.map, "c4a2b" ) && me->v.origin[0] > 225.0f && me->v.origin[1] > 540.0f && me->v.origin[1] < 880.0f )
	{
		if( me->v.origin[0] > 290.0f )
			Ghost_Steer( me, Q_max( 0.0f, 330.0f - me->v.origin[0] ), 920.0f - me->v.origin[1] );
		else
			Ghost_Steer( me, -100.0f, 0.0f );
		return 1;
	}
	{
		float wx = d[0] / Q_max( h, 1.0f ), wy = d[1] / Q_max( h, 1.0f ), in = h > 500.0f ? 1.0f : h < 200.0f || ( h < 260.0f && !Q_strcmp( bot.map, "c4a2a" )) ? -0.6f : 0.0f;

		/* (by the pit: straight off from her, not round her. Her blow, at
		   116 off, threw the user in, K13 PC ga) */
		if( in < 0.0f && !Q_strcmp( bot.map, "c4a2a" ))
			in = -2.5f;

		Ghost_Steer( me, wx * in - wy * side * ( h > 500.0f ? 0.3f : 1.0f ), wy * in + wx * side * ( h > 500.0f ? 0.3f : 1.0f ));
	}
	return 1;
}

/* when a barnacle last held the user, and the frame the user was at when caught */
static double tongue_t;
static int    tongue_at;
/* when the user last jumped off a ladder, and the frame the user makes for */
static double offlad_t;
static int    offlad_at;
/* the button last pressed, and when */
static edict_t *press_e;
static double   press_t;
/* the fight under way, its frame */
static int    fight_at = -1;

static int ride_moves; // the floor under the user has moved in the last second

/* the user stands on something that is moving: a lift, a turning plate */
static qboolean Bot_OnMover( const edict_t *me )
{
	const edict_t *g = ( me->v.flags & FL_ONGROUND ) ? me->v.groundentity : NULL;

	return SV_IsValidEdict( g ) && NUM_FOR_EDICT( g ) > 0 && ( VectorLength( g->v.velocity ) > 1.0f || VectorLength( g->v.avelocity ) > 1.0f );
}

/* a place inside a trigger that kills at a touch, switched on (its
   dmg 100 or more a time: c3a2d's portal while it is not yet safe) */
static qboolean Bot_HurtsAt( const vec3_t p )
{
	for( int i = 1; i < svgame.numEntities; i++ )
	{
		const edict_t *e = &svgame.edicts[i];

		if( e->free || e->v.solid != SOLID_TRIGGER || e->v.dmg < 100.0f || Q_strcmp( SV_GetString( e->v.classname ), "trigger_hurt" ))
			continue;
		if( p[0] >= e->v.absmin[0] && p[0] <= e->v.absmax[0] && p[1] >= e->v.absmin[1] && p[1] <= e->v.absmax[1]
			&& p[2] >= e->v.absmin[2] && p[2] <= e->v.absmax[2] )
			return true;
	}
	return false;
}

/* whether there is floor under the straight line to a place, 80 deep at most */
static int Ghost_FloorTo( edict_t *me, const float *to )
{
	for( int k = 1; k < 12; k++ )
	{
		vec3_t  p, q;
		trace_t h;

		for( int x = 0; x < 3; x++ )
			p[x] = me->v.origin[x] + ( to[x] - me->v.origin[x] ) * k / 12.0f;
		VectorSet( q, p[0], p[1], p[2] - 80.0f );
		h = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NOMONSTERS, me, false );
		if( !h.startsolid && h.fraction >= 1.0f )
			return 0;
	}
	return 1;
}

static int Ghost_Drive( edict_t *me, double now )
{
	float d2;
	int   i, k, end;
	const ghostf_t *g, *tg;
	vec3_t wish;
	float yaw, fx, fy;

	ghost.on = 0;
	if( Q_stricmp( ghost.map, bot.map ))
	{
		Ghost_Load( bot.map );
		ghost.off_until = 0.0;
		ghost.best_t = now;
		ghost.best_at = -1;
		ghost.wait_t = 0.0;
		ghost.clock_t = 0.0;
		ghost.rt = 0.0f;
		ghost.said = 0;
		ghost.back = ghost.retry_j = -1;
		ghost.retries = 0;
		/* (the runner's place from the map before never carried in: its
		   frame 12,000 of c1a0 began c1a0d's window past the HEV suit,
		   K13 PC) */
		ghost.at = 0;
		ghost.fired = -1;
		ghost.done_t = 0.0;
		ghost.load_t = now;
		ghost.passed = -1;
		ghost.use_t = 0.0;
		ghost.ride_t = 0.0;
		ghost.held_t = 0.0;
		ghost.lead_e = ghost.lead_n = ghost.lead_s = 0;
		ghost.lead_t = ghost.lead_h = 0.0;
		lead_i = lead_again = push_i = rev_to = fetch_i = -1;
		rev_n = 0;
		ghost.cart_t = 0.0;
		ghost.shut_i = -1;
		ghost.reacquire = 0;
		ghost.gave_at = -1;
		plan.n = 0;
		plan.next_t = 0.0;
	}
	ghost_foot = me->v.mins[2];
	if( !ghost.n || me->v.movetype == MOVETYPE_NOCLIP )
		return 0;
	/* (the boss's fight under way: wherever it takes the user) */
	if( ghost.use_t && ghost.at >= 0 && ghost.at < ghost.n && ghost.f[ghost.at].must == 13 && ghost.at > ghost.passed )
	{
		if( Ghost_Boss( me, ghost.at, now ))
		{
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		ghost.passed = ghost.at;
		ghost.use_t = 0.0;
	}
	/* up on a barnacle's tongue: looked up at and hit till it lets go, as a
	   player does. Put on the route while it held the user, the game had
	   the user caught from then on, every move begun from a stand: a
	   third of the speed for the rest of the run (c1a1c on, K13 PC) */
	if( !( me->v.flags & FL_ONGROUND ) && me->v.movetype == MOVETYPE_WALK && me->v.waterlevel < 2
		&& me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] < 60.0f * 60.0f )
	{
		edict_t *b = NULL;

		for( int e = 1; e < svgame.numEntities && !b; e++ )
		{
			edict_t *q = &svgame.edicts[e];

			if( !q->free && q->v.classname && q->v.deadflag == DEAD_NO && q->v.health > 0.0f
				&& fabsf( q->v.origin[0] - me->v.origin[0] ) < 28.0f && fabsf( q->v.origin[1] - me->v.origin[1] ) < 28.0f
				&& q->v.origin[2] > me->v.origin[2] && !Q_strcmp( SV_GetString( q->v.classname ), "monster_barnacle" ))
				b = q;
		}
		if( b )
		{
			if( !ghost.held_t )
				ghost.held_t = now;
			if( now - ghost.held_t > 0.4 && now - ghost.held_t < 40.0 )
			{
				vec3_t c, d;

				if( now - ghost.held_t < 0.45 )
					Bot_Say( "rp-bot: on %s caught by a barnacle: hit till it lets go\n", bot.map );
				Ghost_Hold( me, b, 0.0f, now );
				VectorSubtract( b->v.origin, me->v.origin, c );
				c[2] -= me->v.view_ofs[2] + 8.0f;
				VectorAngles( c, d );
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
				ghost.cmd.viewangles[1] = d[1];
				ghost.cmd.buttons = IN_ATTACK;
				plan.n = 0;
				ghost.best_t = now;
				ghost.on = __LINE__;
				/* (where on the track it caught the user: held 240 up the
				   user was nearest a balcony of the runner's way
				   later, and let go the user was; c3a2a, K13 PC) */
				if( tongue_t < ghost.held_t )
					tongue_at = ghost.at;
				tongue_t = now;
				ghost.at = tongue_at;
				ghost.rt = ghost.f[tongue_at].t;
				return 1;
			}
		}
		else
			ghost.held_t = 0.0;
	}
	else
		ghost.held_t = 0.0;
	if( tongue_t > 0.0 && now >= tongue_t && now - tongue_t < 4.0 && tongue_at >= ghost.start[ghost.tr]
		&& tongue_at < ghost.start[ghost.tr] + ghost.len[ghost.tr] )
	{
		ghost.at = tongue_at;
		ghost.rt = ghost.f[tongue_at].t;
		if( !( me->v.flags & FL_ONGROUND ))
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = me->v.v_angle[1];
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		tongue_t = 0.0;
	}
	else if( now - tongue_t > 4.0 || now < tongue_t )
		tongue_t = 0.0;
	/* (before the wait below: that wait stood the user still for the
	   cart's whole time, K13 PC) */
	if( !Q_stricmp( bot.map, "c1a0e" ) && Ghost_Cart( me, now ))
		return 1;
	/* the track done and the level changed by the game's own script (the
	   test chamber's accident, c1a0e): stood and watched, as a player
	   does, wherever the script puts the user, 120 s at most; the
	   route put the user on three times and forced the change, K13 PC */
	if( ghost.done_t )
	{
		if( now - ghost.done_t < ( !Q_stricmp( bot.map, "c1a0e" ) && !ghost.cart_t ? 240.0 : 120.0 ))
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.on = __LINE__;
			return 1;
		}
		ghost.done_t = 0.0;
		ghost.off_until = now + 30.0;
		return 0;
	}
	/* while the route has the user: back on the runner's track the moment
	   the user is within 48 of a place of it still ahead, never only
	   after the 4 s (the route carried the user on past it and the
	   track was never found again: c1a0e, c1a1c, c1a2a, most of a map
	   each, K13 PC) */
	if( now < ghost.off_until )
	{
		static double look_t;

		if( look_t > now )
			look_t = 0.0; // the clock starts again each map

		if( ghost.tr < 0 || now - look_t < 0.25 || ghost.gives )
			return 0;
		look_t = now;
		{
			int e = ghost.start[ghost.tr] + ghost.len[ghost.tr];

			while( e - 1 > ghost.at && ghost.f[e - 1].t - ghost.f[ghost.at].t > 10.0f )
				e--;
			/* (never the place given up at: taken again at once, each
			   take reset the route's own stall clock, and Gordon hung
			   on c1a0e's ladder 200 s with no rescue, K13 PC) */
			for( int j = ghost.gave_at + 25 > ghost.at ? ghost.gave_at + 25 : ghost.at; j < e; j += 4 )
				if( Ghost_D2( &ghost.f[j], me->v.origin ) < 48.0f * 48.0f )
				{
					ghost.off_until = now; // ended below: re-acquired from ghost.at
					break;
				}
		}
		if( now < ghost.off_until )
			return 0;
	}
	if( ghost.off_until > 0.0 )
	{
		ghost.off_until = 0.0;
		ghost.reacquire = 1;
		ghost.rt = 0.0f;
	}
	i = Ghost_Near( me->v.origin, &d2 );
	/* caught by a barnacle's tongue: it is shot, hanging there, as a player
	   does (c3a2a's, c2a4a's: 4 s hung, then "no way", then put on), and
	   the fall after it is the own */
	if( ghost.tr >= 0 )
	{
		static double hung_t, free_t;
		edict_t *b = NULL;

		if( hung_t > now || free_t > now )
			hung_t = free_t = 0.0;
		if( !( me->v.flags & FL_ONGROUND ) && me->v.movetype == MOVETYPE_WALK && me->v.waterlevel < 2 && VectorLength( me->v.velocity ) < 30.0f )
			for( int j = 1; j < svgame.numEntities && !b; j++ )
			{
				edict_t *e = &svgame.edicts[j];

				if( !e->free && e->v.deadflag == DEAD_NO && e->v.health > 0.0f && !Q_strcmp( SV_GetString( e->v.classname ), "monster_barnacle" )
					&& fabsf( e->v.origin[0] - me->v.origin[0] ) < 28.0f && fabsf( e->v.origin[1] - me->v.origin[1] ) < 28.0f
					&& e->v.origin[2] > me->v.origin[2] )
					b = e;
			}
		if( !b )
			hung_t = 0.0;
		else if( !hung_t )
			hung_t = now;
		if( b && now - hung_t > 0.3 && now - hung_t < 30.0 )
		{
			vec3_t c, d;

			if( !free_t )
				Bot_Say( "rp-bot: on %s a barnacle has him: shot with %s\n", bot.map, SV_GetString( me->v.weaponmodel ));
			free_t = now;
			VectorAverage( b->v.absmin, b->v.absmax, c );
			for( int x = 0; x < 3; x++ )
				c[x] -= me->v.origin[x] + me->v.view_ofs[x];
			Ghost_Hold( me, b, VectorLength( c ), now );
			VectorAngles( c, d );
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
			ghost.cmd.viewangles[1] = d[1];
			ghost.cmd.buttons = (int)( now * 8.0 ) & 1 ? IN_ATTACK : 0;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		if( free_t && now - free_t < 3.0 && !( me->v.flags & FL_ONGROUND ))
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		free_t = 0.0;
	}
	/* on a floor that swings (c1a4f's bucket, turned half round by its own
	   button): stood on till it stops, then on from the runner's place
	   nearest to where it set the user down. The ride was over at
	   another time, and Gordon was "102 units off", K13 PC */
	if( ghost.tr >= 0 && ghost.back < 0 )
	{
		static double swing_t;
		static int    swing;
		const edict_t *fl = ( me->v.flags & FL_ONGROUND ) ? me->v.groundentity : NULL;

		if( swing_t > now )
			swing_t = swing = 0;
		if( fl && !Q_strcmp( SV_GetString( fl->v.classname ), "func_door_rotating" ) && VectorLength( fl->v.avelocity ) > 1.0f )
		{
			if( !swing )
				Bot_Say( "rp-bot: on %s the floor swings: stood on\n", bot.map );
			swing = 1;
			swing_t = now;
		}
		if( swing && now - swing_t < 0.4 )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.cmd.buttons = me->v.flags & FL_DUCKING ? IN_DUCK : 0;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		if( swing )
		{
			int e = ghost.start[ghost.tr] + ghost.len[ghost.tr];

			swing = 0;
			d2 = 1e30f;
			/* (never past a thing the story has to have done: c1a4f's
			   generator was left cold, and the rocket never fired) */
			for( int j = ghost.at; j < e && g_t( j ) - g_t( ghost.at ) < 30.0f && !( ghost.f[j].must && j > ghost.passed ); j++ )
			{
				float d = Ghost_D2( &ghost.f[j], me->v.origin );

				if( d < d2 - 1.0f )
				{
					d2 = d;
					i = j;
				}
			}
			/* (the first about as near: the user comes past here again later) */
			for( int j = ghost.at; j < i; j++ )
				if( Ghost_D2( &ghost.f[j], me->v.origin ) < ( sqrtf( d2 ) + 16.0f ) * ( sqrtf( d2 ) + 16.0f ) && j > ghost.at + 25 )
				{
					i = j;
					d2 = Ghost_D2( &ghost.f[j], me->v.origin );
					break;
				}
			Bot_Say( "rp-bot: on %s the floor swung round: on from his frame %d, %.0f from him\n", bot.map, i - ghost.start[ghost.tr], sqrtf( d2 ));
			ghost.at = ghost.best_at = i;
			ghost.fired = i;
			ghost.rt = g_t( i );
			ghost.best_t = now;
		}
	}
	/* (a ride begun is seen through: on the lift, away from the track's
	   place at its far end, the user was "208 off" and the route had the
	   user, with a rescue halfway down, c1a1c, K13 PC) */
	if(( ghost.lead_s == 1 || ghost.lead_s == 2 ) && ghost.back < 0 )
	{
		i = ghost.at; // off from the place to see who follows, never off the track
		d2 = 0.0f;
	}
	/* stood on a lift under way, the ride on it the next thing to do: the
	   user is on it (c4a1e's plate, leapt onto as it rose: judged by the
	   place it was to be at the bottom, the user walked off it again, K13
	   PC dn) */
	if( ghost.tr >= 0 && !ghost.ride_t && ghost.back < 0 && ( me->v.flags & FL_ONGROUND ) && me->v.groundentity
		&& fabsf( me->v.groundentity->v.velocity[2] ) > 8.0f
		&& ( !Q_strncmp( SV_GetString( me->v.groundentity->v.classname ), "func_plat", 9 ) || !Q_strcmp( SV_GetString( me->v.groundentity->v.classname ), "func_train" )))
	{
		const edict_t *lift = me->v.groundentity;
		int end = ghost.start[ghost.tr] + ghost.len[ghost.tr];

		for( int q = Q_max( ghost.at, ghost.passed + 1 ), n = 0; q < end && n < 60; q++, n++ )
			if( ghost.f[q].must == 3 )
			{
				if( ghost.f[q].org[0] > lift->v.absmin[0] && ghost.f[q].org[0] < lift->v.absmax[0]
					&& ghost.f[q].org[1] > lift->v.absmin[1] && ghost.f[q].org[1] < lift->v.absmax[1] )
				{
					ghost.passed = Q_max( ghost.passed, q - 1 );
					ghost.at = ghost.best_at = ghost.fired = i = q;
					ghost.rt = ghost.f[q].t;
					d2 = 0.0f;
					plan.n = 0;
				}
				break;
			}
			else if( ghost.f[q].must > 1 && ghost.f[q].must != 12 )
				break;
	}
	if( ghost.ride_t && ghost.ride_i > ghost.passed && ghost.back < 0 )
	{
		i = ghost.ride_i;
		d2 = 0.0f;
	}
	if( ghost.tr >= 0 && foe_i >= 0 && ( ghost.back >= 0 || ghost.passed >= foe_i || !ghost.use_t ))
		foe_i = -1;
	if( ghost.tr >= 0 && foe_i >= 0 )
	{
		i = foe_i;
		d2 = 0.0f;
	}
	/* (a crate being pushed: its place is far ahead of the user all the while) */
	if( ghost.tr >= 0 && ( ghost.use_t || push_i == ghost.at ) && ghost.f[ghost.at].must == 23 && ghost.at > ghost.passed && ghost.back < 0 )
	{
		i = ghost.at;
		d2 = 0.0f;
	}
	/* where the runner stood still (a door, a scientist the user waited for):
	   every frame there is as near, and the nearest never moved on; so
	   while Gordon is within 16 of the runner's place at the runner's own
	   clock, the clock runs with the game's (K13 PC, c1a0 at its frame 1,
	   the runner waiting for the door) */
	if( i >= 0 && ghost.tr >= 0 && ghost.clock_t > 0.0 && now > ghost.clock_t )
	{
		int c;

		/* the runner's clock, a time of its own (a frame after a hitch of
		   the user's, 0.05-0.1 s, was never reached by one step from
		   the frame the user was at: c1a0's frame 3, K13 PC) */
		if( ghost.rt < ghost.f[ghost.at].t )
			ghost.rt = ghost.f[ghost.at].t;
		ghost.rt += (float)( now - ghost.clock_t );
		c = Ghost_At( ghost.at, ghost.rt - ghost.f[ghost.at].t );
		{
			int far = Ghost_Lim( me->v.origin, ghost.at );

			if( c > far )
				c = far;
		}
		if( c > i && Ghost_D2( &ghost.f[c], me->v.origin ) < 16.0f * 16.0f )
		{
			i = c;
			d2 = Ghost_D2( &ghost.f[c], me->v.origin );
		}
		else if( c > i )
			ghost.rt = ghost.f[i].t; // the user isn't where the runner went: the clock waits for the user
	}
	ghost.clock_t = now;
	/* going back to try a missed jump again: the runner's place a second
	   before it, steered to, then the play from there */
	if( ghost.back >= 0 )
	{
		float bd2 = Ghost_D2( &ghost.f[ghost.back], me->v.origin );

		i = ghost.back;
		d2 = bd2 < 95.0f * 95.0f ? bd2 : 95.0f * 95.0f; // the user came this way: a walk back, never "off"
		if( bd2 < 24.0f * 24.0f && now < ghost.hold_until )
		{
			/* standing back while it passes */
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( ghost.f[i].ang, ghost.cmd.viewangles );
			ghost.cmd.forwardmove = -me->v.velocity[0] * cosf( DEG2RAD( ghost.f[i].ang[1] )) - me->v.velocity[1] * sinf( DEG2RAD( ghost.f[i].ang[1] ));
			ghost.cmd.buttons = ghost.f[i].btn & IN_DUCK;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		if(( bd2 < 24.0f * 24.0f && now >= ghost.hold_until ) || now - ghost.back_t > 6.0 + ( ghost.hold_until > now ? ghost.hold_until - now : 0.0 ))
		{
			ghost.back = -1;
			ghost.rt = ghost.f[i].t;
		}
		ghost.best_t = now;
	}
	/* a monster where the runner's way goes, 1 s: give way, as a player
	   steps back for a scientist walking a scripted path that waits for
	   the user (c1a0e's airlock, test_airlock_sci2: each waited on the
	   other, K13 PC; the runner's own play steps aside there) */
	else if( i >= 0 && ( me->v.flags & FL_ONGROUND ))
	{
		const ghostf_t *to = &ghost.f[Ghost_At( i, 0.3f )];
		vec3_t  q;
		trace_t tr;

		VectorSet( q, to->org[0], to->org[1], me->v.origin[2] );
		tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, q, MOVE_NORMAL, me, false );
		/* (a friend only: a zombie is fought, never waited for; c1a1a,
		   K13 PC) */
		if( ghost.lead_s != 1 && tr.fraction < 1.0f && tr.ent && ( tr.ent->v.flags & FL_MONSTER ) && tr.ent->v.deadflag == DEAD_NO
			&& Bot_Friendly( SV_GetString( tr.ent->v.classname )) && VectorLength( me->v.velocity ) < 40.0f )
		{
			if( !ghost.mon_t )
				ghost.mon_t = now;
			if( now - ghost.mon_t > 1.0 )
			{
				int b;

				/* (64 back along the way, never a time: the play there is
				   sampled 20 a second, and 1 s back was 4 units, the
				   scientist still blocked, c1a0e, K13 PC) */
				for( b = i; b > ghost.start[ghost.tr] && g_t( i ) - g_t( b ) < 6.0f
					&& Ghost_D2( &ghost.f[b], me->v.origin ) < 64.0f * 64.0f; b-- )
					;
				ghost.back = b;
				ghost.back_t = now;
				ghost.hold_until = now + 3.0;
				ghost.mon_t = 0.0;
				ghost.fired = b;
				ghost.best_at = b;
				ghost.best_t = now;
				Bot_Say( "rp-bot: on %s %s in the runner's way: stepping back to his frame %d for it\n", bot.map,
					SV_GetString( tr.ent->v.classname ), b - ghost.start[ghost.tr] );
				i = b;
				d2 = 95.0f * 95.0f;
			}
		}
		else
			ghost.mon_t = 0.0;
	}
	/* flung up by a launch pad (Lambda's teleport cores, c2a5f's pods): no
	   jump a player makes is faster than 330 up. The user is steered to
	   where the runner came down, by the time left in the air, and never
	   judged off the track on the way: how high it throws the user differs
	   each time */
	{
		static int    flung_i = -1, thrown;
		static double flung_t;

		if( flung_t > now )
			flung_i = -1;
		/* (thrown by a push that lasts: where to is looked at anew till the
		   top, and the user lets it carry the user; steered at once the
		   user braked c1a4's throw and came down where the user stood) */
		if( flung_i >= 0 && thrown && !( me->v.flags & FL_ONGROUND ) && me->v.velocity[2] > 330.0f )
			flung_i = -1;
		if( flung_i < 0 && ghost.back < 0 && !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2
			&& me->v.movetype == MOVETYPE_WALK && me->v.velocity[2] > 330.0f )
		{
			int k = i >= 0 ? i : ghost.at, end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, n = 0, up = 0;

			/* (only where the runner himself goes up from here soon: a leap
			   out of c2a1a's flooded pit was taken for a pad) */
			for( int j = k; j < end && j < k + 200 && !up; j++ )
				up = !ghost.f[j].ground && ghost.f[j].org[2] > ghost.f[k].org[2] + 70.0f;
			thrown = !up;
			/* (a long wind up a shaft is no pad: held to the runner's way in it,
			   "blown up the shaft" below. c1a4e's silo fan, the landing 12
			   s and 1,500 up from there: steered at it from the ladder, the
			   user came down 144 off, K13 PC) */
			int far9 = k;

			for( int a = 0; up && far9 < end && !( ghost.f[far9].ground && a > 10 ); far9++ )
				a = ghost.f[far9].ground ? 0 : a + 1;
			if( up && far9 < end && g_t( far9 ) - g_t( k ) > 5.5f )
				k = end;
			else
			if( !up && me->v.velocity[2] > 330.0f )
			{
				/* thrown where the track only walks (c1a4's cart as it hits
				   the bars): the place on it the user comes down
				   nearest to */
				float bd = 500.0f * 500.0f, vz = me->v.velocity[2];
				int   b = end;

				for( int j = k + 1; j < end && g_t( j ) - g_t( k ) < 10.0f; j++ )
				{
					float h = me->v.origin[2] - ghost.f[j].org[2], q = vz * vz + 1600.0f * h, t, dx, dy;

					if( ghost.f[j].must )
						break;
					if( !ghost.f[j].ground || q < 0.0f || Ghost_D2( &ghost.f[j], me->v.origin ) < 220.0f * 220.0f )
						continue;
					t = ( vz + sqrtf( q )) / 800.0f;
					dx = me->v.origin[0] + me->v.velocity[0] * t - ghost.f[j].org[0];
					dy = me->v.origin[1] + me->v.velocity[1] * t - ghost.f[j].org[1];
					if( dx * dx + dy * dy < bd )
					{
						bd = dx * dx + dy * dy;
						b = j;
					}
				}
				k = b;
			}
			else
			{
				if( !up )
					k = end;
				while( k < end && ghost.f[k].ground )
					k++;
				/* (the first floor after a long flight, not a step's own) */
				for( ; k < end && !( ghost.f[k].ground && n > 10 ); k++ )
					n = ghost.f[k].ground ? 0 : n + 1;
			}
			if( k < end )
			{
				static double said_t;

				flung_i = k;
				flung_t = now;
				if( now - said_t > 1.0 || said_t > now )
				Bot_Say( "rp-bot: on %s flung up, %.0f a second: steered to the runner's landing, frame %d\n", bot.map,
					me->v.velocity[2], k - ghost.start[ghost.tr] );
				said_t = now;
			}
		}
		else if( flung_i >= 0 && (( me->v.flags & FL_ONGROUND ) || me->v.waterlevel >= 2 || now - flung_t > 6.0 ))
		{
			if( Ghost_D2( &ghost.f[flung_i], me->v.origin ) < 200.0f * 200.0f )
			{
				ghost.at = i = flung_i;
				ghost.rt = ghost.f[i].t;
				ghost.best_at = i;
				ghost.best_t = now;
				d2 = Ghost_D2( &ghost.f[i], me->v.origin );
				if( ghost.fired < i )
					ghost.fired = i;
				/* (thrown off the ride: that is over, not gone back for; the user
				   ran back to c1a4's wrecked cart, into the pit, K13 PC) */
				/* (and where the runner was thrown off it too) */
				if( thrown || ( ghost.ride_t && ghost.ride_i < i ))
				{
					if( ghost.passed < i )
						ghost.passed = i;
					ghost.ride_t = 0.0;
				}
			}
			Bot_Say( "rp-bot: on %s down again, %.0f from the runner's landing\n", bot.map, sqrtf( Ghost_D2( &ghost.f[flung_i], me->v.origin )));
			flung_i = -1;
		}
		if( flung_i >= 0 )
		{
			const ghostf_t *l = &ghost.f[flung_i];
			float vz = me->v.velocity[2], g = 800.0f, h = me->v.origin[2] - l->org[2], q = vz * vz + 2.0f * g * h;
			float t = Q_max( 0.15f, ( vz + sqrtf( Q_max( q, 0.0f ))) / g );
			float wx = ( l->org[0] - me->v.origin[0] ) / t - me->v.velocity[0], wy = ( l->org[1] - me->v.origin[1] ) / t - me->v.velocity[1];

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = RAD2DEG( atan2f( wy, wx ));
			/* (HL adds speed in the air only along the key, up to 30: asked for
			   within that of the way it adds none, c2a5g's second pad,
			   317 wide. Turned across the way instead, as a player
			   air-strafes) */
			{
				float sp = sqrtf( me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] );

				if( sp > 30.0f )
				{
					float vy = RAD2DEG( atan2f( me->v.velocity[1], me->v.velocity[0] )), da = ghost.cmd.viewangles[1] - vy;
					float least = RAD2DEG( acosf( 5.0f / sp ));

					da -= 360.0f * floorf(( da + 180.0f ) / 360.0f );
					if( fabsf( da ) < least )
						ghost.cmd.viewangles[1] = vy + ( da < 0.0f ? -least : least );
				}
			}
			if( wx * wx + wy * wy > 100.0f && !( thrown && me->v.velocity[2] > 0.0f ))
			{
				ghost.cmd.forwardmove = 320.0f;
				ghost.cmd.buttons = IN_FORWARD;
			}
			plan.n = 0;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* in the water a current takes the user wide of the runner's line:
	   the nearest of it the user can swim straight to taken up, not
	   the route (c2a4b's channel, off 124, K13 PC) */
	if( i >= 0 && d2 > 90.0f * 90.0f && me->v.waterlevel >= 2 )
	{
		int   lo = Q_max( ghost.start[ghost.tr], i - 200 ), hi = Q_min( ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, i + 400 ), b = -1;
		float bd = 320.0f * 320.0f;

		for( int k = lo; k <= hi && ghost.f[k].must <= 0; k += 4 )
		{
			float d = Ghost_D2( &ghost.f[k], me->v.origin );
			trace_t tr;

			if( d >= bd )
				continue;
			tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, ghost.f[k].org, MOVE_NOMONSTERS, me, false );
			if( tr.startsolid || tr.fraction < 1.0f )
				continue;
			bd = d;
			b = k;
		}
		if( b >= 0 )
		{
			i = b;
			ghost.at = b;
			ghost.rt = ghost.f[b].t;
			d2 = 60.0f * 60.0f;
		}
	}
	/* off the track (a door shut where the runner's was open, a monster in
	   the way): the route has the user for 4 s, then the track is
	   looked for again from where it was */
	/* (off only when the runner's place isn't in a clear line from the
	   user: a gap the user can walk is pulled shut. A level change
	   touched at another place than the runner's arrives as far from
	   the track: c1a0e's 142, handed to the route at once, K13 PC) */
	/* (a step up on the way allowed for: the trace from a step's height
	   above the user; and to 512: c1a0d's entry, the runner's start
	   158-277 away across the tram's platform, K13 PC) */
	if( i >= 0 && d2 > 96.0f * 96.0f && d2 < 512.0f * 512.0f )
	{
		vec3_t  a, b;
		trace_t tr;

		VectorCopy( me->v.origin, a );
		a[2] += 18.0f;
		VectorSet( b, ghost.f[i].org[0], ghost.f[i].org[1], a[2] + ( ghost.f[i].org[2] - me->v.origin[2] ));
		tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );

		if( !tr.startsolid && tr.fraction >= 1.0f )
			d2 = 95.0f * 95.0f;
	}
	/* (in the middle of a move the user chose: judged when it is done.
	   Xen's first long jump, 1,600 units and on its line, was taken
	   from the user) */
	/* (and to the end of its flight, and down at the place it was for: c2a5's
	   drop took 0.1 s longer than planned, and the user was "244 off" as the
	   user landed 31 from it, K13 PC eh) */
	if( i >= 0 && d2 > 96.0f * 96.0f && plan.n && ( !( me->v.flags & FL_ONGROUND ) || Ghost_D2( &ghost.f[plan.goal], me->v.origin ) < 64.0f * 64.0f ))
		d2 = 95.0f * 95.0f;
	/* (on a belt that carries the user to a place further along the track:
	   from that place on. c2a4b's three belts: over on the middle one
	   early, the user was 140 short of where it goes, K13 PC) */
	if( i >= 0 && d2 > 48.0f * 48.0f && ghost.back < 0 && ( me->v.flags & FL_ONGROUND ) && me->v.groundentity
		&& ( me->v.groundentity->v.flags & FL_CONVEYOR ) && me->v.groundentity->v.speed > 50.0f )
	{
		const edict_t *g = me->v.groundentity;
		float bd = 48.0f * 48.0f;
		int   at = -1;

		for( int j = i + 1; j < ghost.start[ghost.tr] + ghost.len[ghost.tr] && g_t( j ) - g_t( i ) < 5.0f; j++ )
		{
			float dx = ghost.f[j].org[0] - me->v.origin[0], dy = ghost.f[j].org[1] - me->v.origin[1];
			float along = dx * g->v.movedir[0] + dy * g->v.movedir[1], across = dx * g->v.movedir[1] - dy * g->v.movedir[0];

			if( ghost.f[j].ground && fabsf( ghost.f[j].org[2] - me->v.origin[2] ) < 20.0f && along > 0.0f && along < 300.0f && across * across < bd )
			{
				at = j;
				break;
			}
		}
		if( at >= 0 )
		{
			if( ghost.said != 3 )
				Bot_Say( "rp-bot: on %s carried by a belt to the runner's frame %d, not %d\n", bot.map, at - ghost.start[ghost.tr], i - ghost.start[ghost.tr] );
			ghost.said = 3;
			i = at;
			d2 = Q_min( Ghost_D2( &ghost.f[i], me->v.origin ), 95.0f * 95.0f );
		}
	}
	/* (off a ladder by a jump: on to the floor the user jumped for, till the
	   user lands. The climb's last frames were nearer, and the user braked
	   in the air back to them and fell the shaft, c3a2c, K13 PC) */
	if( offlad_t > now || ( me->v.flags & FL_ONGROUND ))
		offlad_t = 0.0;
	if( i >= 0 && offlad_t && now - offlad_t < 3.0 && offlad_at < ghost.start[ghost.tr] + ghost.len[ghost.tr] )
	{
		i = offlad_at;
		d2 = 32.0f * 32.0f;
	}
	/* (a fight on a lift that goes on turning under the user: still at the
	   place, the ride after it takes the user back. c4a1e's second lift,
	   K13 PC) */
	if( !ghost.use_t || fight_at <= ghost.passed || fight_at < ghost.start[ghost.tr] || fight_at >= ghost.start[ghost.tr] + ghost.len[ghost.tr] || ghost.f[fight_at].must != 8 )
		fight_at = -1;
	else if( i >= 0 && ghost.back < 0 && me->v.groundentity && me->v.groundentity->v.movetype == MOVETYPE_PUSH )
		i = fight_at; // (the frame before was nearer: the fight was left unended)
	if( i >= 0 && ghost.use_t && ghost.f[i].must == 8 && ghost.back < 0 && ( me->v.flags & FL_ONGROUND )
		&& me->v.groundentity && me->v.groundentity->v.solid == SOLID_BSP && me->v.groundentity->v.movetype == MOVETYPE_PUSH )
		d2 = Q_min( d2, 32.0f * 32.0f );
	/* (blown up a shaft the runner is blown up too: the place on the way up
	   is the one at that height, wherever across the shaft. c1a4e's silo
	   fan threw the user 177 aside with a blade, and the user was in the
	   very wind that takes the user up, K13 PC) */
	if( i >= 0 && d2 > 96.0f * 96.0f && ghost.back < 0 && !( me->v.flags & FL_ONGROUND ) && ( me->v.basevelocity[2] > 100.0f || me->v.velocity[2] + me->v.basevelocity[2] > 300.0f ))
		for( int j = i, a = 0; j < ghost.start[ghost.tr] + ghost.len[ghost.tr] && g_t( j ) - g_t( i ) < 8.0f; j++ )
		{
			float dx = ghost.f[j].org[0] - me->v.origin[0], dy = ghost.f[j].org[1] - me->v.origin[1];

			a = ghost.f[j].ground ? 0 : a + 1;
			if( a > 8 && ghost.f[j].vz > 100.0f && ghost.f[j].org[2] > me->v.origin[2] && dx * dx + dy * dy < 420.0f * 420.0f )
			{
				if( ghost.said != 4 )
					Bot_Say( "rp-bot: on %s blown up the shaft: at the runner's frame %d, %.0f across from him\n", bot.map, j - ghost.start[ghost.tr], sqrtf( dx * dx + dy * dy ));
				ghost.said = 4;
				i = j;
				d2 = 95.0f * 95.0f;
				break;
			}
		}
	/* (in a fall the runner takes too, faster or off another part of the
	   edge: judged where the user lands; c2a1's ladder shaft, c1a4k's
	   ledges) */
	if( i >= 0 && d2 > 96.0f * 96.0f && !( me->v.flags & FL_ONGROUND ) && me->v.movetype != MOVETYPE_FLY && me->v.velocity[2] < -40.0f )
		for( int j = i; j < ghost.start[ghost.tr] + ghost.len[ghost.tr] && g_t( j ) - g_t( i ) < 4.0f; j++ )
		{
			float dx = ghost.f[j].org[0] - me->v.origin[0], dy = ghost.f[j].org[1] - me->v.origin[1];

			if( ghost.f[j].org[2] < me->v.origin[2] + 40.0f && dx * dx + dy * dy < 200.0f * 200.0f )
			{
				d2 = 95.0f * 95.0f;
				break;
			}
		}
	/* (what a pressed button came to, 3 s on) */
	if( press_e && ( press_e->free || press_t > now ))
		press_e = NULL;
	if( press_e && now - press_t > 3.0 )
	{
		const edict_t *to = NULL;

		for( int k = 1; k < svgame.numEntities && !to; k++ )
			if( !svgame.edicts[k].free && press_e->v.target && !Q_strcmp( SV_GetString( svgame.edicts[k].v.targetname ), SV_GetString( press_e->v.target )))
				to = &svgame.edicts[k];
		Bot_Say( "rp-bot: on %s that button now: frame %.0f, turned (%.0f %.0f %.0f), its %s's speed %.0f\n", bot.map, press_e->v.frame,
			press_e->v.angles[0], press_e->v.angles[1], press_e->v.angles[2], to ? SV_ClassName( to ) : "nothing", to ? to->v.speed : 0.0f );
		press_e = NULL;
	}
	/* (the belt the user stands on, said when it is another or turns round) */
	if(( me->v.flags & FL_ONGROUND ) && me->v.groundentity && !Q_strcmp( SV_ClassName( me->v.groundentity ), "func_conveyor" ))
	{
		static const edict_t *belt;
		static float          belt_s;
		const edict_t        *e = me->v.groundentity;

		if( belt != e || belt_s != e->v.speed )
			Bot_Say( "rp-bot: on %s on the belt %s: %.0f a second to (%.1f %.1f)\n", bot.map, SV_GetString( e->v.targetname ), e->v.speed,
				e->v.movedir[0], e->v.movedir[1] );
		/* (what rides the belt with the user, near: a taping's log) */
		{
			static double ride_t;

			if( bot_fine > 0 && ( now - ride_t > 0.3 || ride_t > now ))
			{
				ride_t = now;
				for( int k = 1 + svs.maxclients; k < svgame.numEntities; k++ )
				{
					const edict_t *q = &svgame.edicts[k];
					float x = ( q->v.absmin[0] + q->v.absmax[0] ) * 0.5f, y = ( q->v.absmin[1] + q->v.absmax[1] ) * 0.5f;

					if( !q->free && VectorLength( q->v.velocity ) > 1.0f && !Q_strcmp( SV_ClassName( q ), "func_train" )
						&& fabsf( x - me->v.origin[0] ) < 400.0f && fabsf( y - me->v.origin[1] ) < 400.0f )
						Bot_Say( "rp-bot: on %s a crate %d at (%.0f %.0f %.0f), going (%.0f %.0f), he at (%.0f %.0f %.0f)\n", bot.map, k, x, y, q->v.absmin[2],
							q->v.velocity[0], q->v.velocity[1], me->v.origin[0], me->v.origin[1], me->v.origin[2] );
				}
			}
		}
		belt = e;
		belt_s = e->v.speed;
	}
	/* (carried along on a turning floor while the user waits there) */
	if( i >= 0 && ghost.use_t && ghost.back < 0 && ( me->v.flags & FL_ONGROUND ) && me->v.groundentity && fabsf( me->v.groundentity->v.avelocity[1] ) > 5.0f )
		for( int j = Q_max( i - 40, ghost.start[ghost.tr] ); j < ghost.start[ghost.tr] + ghost.len[ghost.tr] && j < i + 40; j++ )
			if( ghost.f[j].must == 17 && j > ghost.passed )
			{
				i = j;
				d2 = 0.0f;
				break;
			}
	/* (on a turning floor that carries the user off the runner's line: the
	   user is on the way still, and steps off it where the way goes on.
	   c3a2f's outer ring, landed on short of the disc inside it, K13 PC) */
	if( i >= 0 && ghost.back < 0 && d2 > 96.0f * 96.0f && d2 < 420.0f * 420.0f && ( me->v.flags & FL_ONGROUND ) && me->v.groundentity
		&& fabsf( me->v.groundentity->v.avelocity[1] ) > 5.0f )
		d2 = 95.0f * 95.0f;
	/* (back along the way to who the user leads, who stopped on it: from
	   place to place as the user came, never straight across; then asked
	   there) */
	if( rev_to >= 0 && ghost.tr >= 0 )
	{
		if( rev_at < ghost.start[ghost.tr] || rev_at >= ghost.start[ghost.tr] + ghost.len[ghost.tr] || now - rev_t > 40.0 || rev_t > now )
			rev_to = -1;
		else
		{
			while( rev_at > rev_to && Ghost_D2( &ghost.f[rev_at], me->v.origin ) < 40.0f * 40.0f )
				rev_at--;
			if( rev_at <= rev_to && Ghost_D2( &ghost.f[rev_to], me->v.origin ) < 40.0f * 40.0f )
			{
				const edict_t *s = ghost.lead_e > 0 && ghost.lead_e < svgame.numEntities ? &svgame.edicts[ghost.lead_e] : NULL;

				i = rev_to;
				d2 = Ghost_D2( &ghost.f[i], me->v.origin );
				/* (the user came on as Gordon came back: the user
				   follows still, and isn't asked, which would
				   stop the user) */
				/* (nor the first time the user is found standing: gone back to
				   and led on closer, and only if that doesn't move the
				   user, asked) */
				/* (stopped well off the way: gone up to over the open floor.
				   Called to from the way, 309 off, c2a5f's guard stood till
				   the time ran out, K13 PC gc) */
				if( s && !s->free && s->v.deadflag == DEAD_NO && VectorDistance( rev_o, s->v.origin ) < 60.0f && fabsf( s->v.origin[2] - me->v.origin[2] ) < 60.0f
					&& Ghost_D2( &ghost.f[i], s->v.origin ) > 150.0f * 150.0f && Ghost_D2( &ghost.f[i], s->v.origin ) < 700.0f * 700.0f
					&& Ghost_FloorTo( me, s->v.origin ))
				{
					fetch_i = i;
					fetch_s = fetch_e = 0;
					fetch_t = now;
					Bot_Say( "rp-bot: on %s goes up to who he leads, %.0f off\n", bot.map, sqrtf( Ghost_D2( &ghost.f[i], s->v.origin )));
				}
				else if( s && !s->free && ghost.lead_s == 3 && ( !rev_ask || VectorDistance( rev_o, s->v.origin ) > 60.0f ))
					Bot_Say( "rp-bot: on %s fetched, he has come %.0f: on with him, closer\n", bot.map, VectorDistance( rev_o, s->v.origin ));
				else
				{
					lead_again = i;
					ghost.lead_s = 0;
				}
				ghost.lead_t = ghost.lead_h = 0.0;
				rev_to = -1;
			}
			else
			{
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
				/* (straight at the last place but one: the user has
				   walked it; steered round only where the user
				   has stopped) */
				if( me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] > 60.0f * 60.0f || now - rev_t < 1.0 )
				{
					ghost.cmd.viewangles[1] = RAD2DEG( atan2f( ghost.f[rev_at].org[1] - me->v.origin[1], ghost.f[rev_at].org[0] - me->v.origin[0] ));
					ghost.cmd.forwardmove = 320.0f;
					ghost.cmd.buttons = IN_FORWARD;
				}
				else
					Ghost_Steer( me, ghost.f[rev_at].org[0] - me->v.origin[0], ghost.f[rev_at].org[1] - me->v.origin[1] );
				plan.n = 0;
				ghost.at = ghost.best_at = ghost.fired = rev_at;
				ghost.rt = ghost.f[rev_at].t;
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
		}
	}
	/* up to who the user leads where the user stands, off the way: what
	   holds the user there shot if it shows, the user asked if coming
	   near the user was not enough last time, and back to the way */
	if( fetch_i >= 0 && ghost.tr >= 0 )
	{
		edict_t *s = ghost.lead_e > 0 && ghost.lead_e < svgame.numEntities ? &svgame.edicts[ghost.lead_e] : NULL;
		float    x = 0.0f, y = 0.0f;
		int      done = !s || s->free || s->v.deadflag != DEAD_NO || now - fetch_t > 90.0 || fetch_t > now;

		if( !done )
		{
			vec3_t   eye, c, d;
			edict_t *f = NULL;

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			VectorAdd( me->v.origin, me->v.view_ofs, eye );
			if( !fetch_e && ( fetch_e = Ghost_HisFoe( me )))
			{
				fetch_ft = now;
				Bot_Say( "rp-bot: on %s what holds him, a %s, shot from here\n", bot.map, SV_ClassName( &svgame.edicts[fetch_e] ));
				Cbuf_AddText( "weapon_9mmhandgun\nweapon_357\n" );
			}
			if( fetch_e )
			{
				f = &svgame.edicts[fetch_e];
				if( f->free || f->v.deadflag != DEAD_NO || f->v.health <= 0.0f || now - fetch_ft > 15.0 || !Ghost_SeesBody( me, eye, f ))
				{
					fetch_e = 0;
					f = NULL;
				}
			}
			if( f )
			{
				static const int part[] = { 1, 3, 6, 7, 4, 5, 2 };
				vec3_t a;

				VectorAverage( f->v.absmin, f->v.absmax, c );
				for( int p = 0; p < (int)ARRAYSIZE( part ); p++ )
					if( Bot_HitboxMid( f, part[p], a ) && Bot_HitsGroup( me, eye, a, f, part[p] ))
					{
						VectorCopy( a, c );
						break;
					}
				VectorSubtract( c, eye, c );
				VectorAngles( c, d );
				ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
				ghost.cmd.viewangles[1] = d[1];
				ghost.cmd.buttons = (int)( now * 8.0 ) & 1 ? IN_ATTACK : 0;
			}
			else if( fetch_s < 2 )
			{
				x = s->v.origin[0] - me->v.origin[0];
				y = s->v.origin[1] - me->v.origin[1];
				if( fetch_s == 1 )
				{
					if( now - fetch_ft > 1.0 )
						fetch_s = 2;
				}
				else if( x * x + y * y > 56.0f * 56.0f )
					Ghost_Steer( me, x, y );
				else
				{
					if( rev_ask )
					{
						for( int k = 0; k < 3; k++ )
							c[k] = ( s->v.absmin[k] + s->v.absmax[k] ) * 0.5f - eye[k];
						VectorAngles( c, d );
						ghost.cmd.viewangles[0] = -d[0] < -180.0f ? -d[0] + 360.0f : -d[0];
						ghost.cmd.viewangles[1] = d[1];
						ghost.cmd.buttons = IN_USE;
					}
					Bot_Say( "rp-bot: on %s up to who he leads%s\n", bot.map, rev_ask ? ", asked" : "" );
					fetch_s = 1;
					fetch_ft = now;
				}
			}
			else
			{
				x = ghost.f[fetch_i].org[0] - me->v.origin[0];
				y = ghost.f[fetch_i].org[1] - me->v.origin[1];
				if( x * x + y * y > 40.0f * 40.0f )
					Ghost_Steer( me, x, y );
				else
					done = 1;
			}
		}
		if( !done )
		{
			plan.n = 0;
			ghost.at = ghost.best_at = ghost.fired = fetch_i;
			ghost.rt = ghost.f[fetch_i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		if( s && !s->free )
			Bot_Say( "rp-bot: on %s back on the way, who he leads %.0f off\n", bot.map, sqrtf( Ghost_D2( &ghost.f[fetch_i], s->v.origin )));
		i = fetch_i;
		d2 = Ghost_D2( &ghost.f[i], me->v.origin );
		ghost.lead_h = 0.0;
		fetch_i = -1;
	}
	/* (just come in, and carried on past the runner's first place while the
	   map settled: walked back to it, 6 s at most, never given up at once.
	   c4a1b, 154 off, K13 PC dd) */
	if( i >= 0 && d2 > 48.0f * 48.0f && d2 < 450.0f * 450.0f && ghost.tr >= 0 && ghost.back < 0 && i < ghost.start[ghost.tr] + 40 )
	{
		static double in_t;
		static int    in_tr = -1;
		static char   in_map[64];

		if( in_tr != ghost.tr || in_t > now || Q_strcmp( in_map, bot.map ))
		{
			in_tr = ghost.tr;
			in_t = now;
			Q_strncpy( in_map, bot.map, sizeof( in_map ));
			if( d2 > 96.0f * 96.0f )
				Bot_Say( "rp-bot: on %s %.0f past the runner's first place: walks back to it\n", bot.map, sqrtf( d2 ));
		}
		if( now - in_t < 6.0 && d2 > 96.0f * 96.0f && ( me->v.flags & FL_ONGROUND ))
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			Ghost_Steer( me, ghost.f[i].org[0] - me->v.origin[0], ghost.f[i].org[1] - me->v.origin[1] );
			ghost.at = ghost.best_at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* fallen off the way, or knocked off it by a shot in the middle of a leap
	   (c4a1e's plate, an alien's bolt, K13 PC dj): what a player does, down
	   where the user is, back to the last place of the way the user can
	   walk to, and up again. The things of the story done once are not done
	   again; lifts and leaps are. Six times a map at most */
	if( ghost.tr >= 0 && ghost.back < 0 )
	{
		static double redo_load = -1.0, air_t;
		static int    redos;

		if( redo_load != ghost.load_t )
		{
			redo_load = ghost.load_t;
			redos = 0;
			air_t = 0.0;
			redo_to = -1;
		}
		if( i >= 0 && redo_to >= 0 )
		{
			for( int q = ghost.passed + 1; q <= redo_to && q <= i + 40; q++ )
			{
				int k = ghost.f[q].must;

				if( k == 1 || k == 4 || k == 8 || k == 10 || k == 13 || k == 14 || k == 15 || k == 21 )
					ghost.passed = q;
				else if( k )
					break;
			}
			if( i > redo_to )
				redo_to = -1;
		}
		if( i >= 0 && d2 <= 96.0f * 96.0f )
			air_t = 0.0;
		else if( redos < 6 && ghost.at > ghost.start[ghost.tr] + 40 && d2 < 4000.0f * 4000.0f )
		{
			int down = ( me->v.flags & FL_ONGROUND ) || me->v.waterlevel >= 2 || me->v.movetype == MOVETYPE_FLY, to = -1;

			if( air_t == 0.0 || air_t > now )
				air_t = now;
			if( !down && now - air_t < 6.0 )
			{
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
			for( int j = ghost.at - 1; down && to < 0 && j >= ghost.start[ghost.tr]; j-- )
			{
				const ghostf_t *g = &ghost.f[j];
				trace_t w;
				vec3_t  a, b;

				if(( !g->ground && me->v.waterlevel < 2 ) || fabsf( g->org[2] - me->v.origin[2] ) > 40.0f || Ghost_D2( g, me->v.origin ) > 360.0f * 360.0f )
					continue;
				VectorCopy( me->v.origin, a );
				VectorCopy( g->org, b );
				a[2] += 18.0f;
				b[2] += 18.0f;
				w = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
				if( w.startsolid || w.fraction < 1.0f )
					continue;
				/* (floor all the way: no pit walked into) */
				for( int k = 1; k < 8 && w.fraction >= 0.0f && me->v.waterlevel < 2; k++ )
				{
					vec3_t  p, q;
					trace_t h;

					for( int x = 0; x < 3; x++ )
						p[x] = a[x] + ( b[x] - a[x] ) * k / 8.0f;
					VectorSet( q, p[0], p[1], p[2] - 80.0f );
					h = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NOMONSTERS, me, false );
					if( h.fraction >= 1.0f )
						w.fraction = -1.0f;
				}
				if( w.fraction >= 0.0f )
					to = j;
			}
			if( to >= 0 )
			{
				redos++;
				redo_to = Q_max( redo_to, Q_max( ghost.passed, ghost.at ));
				Bot_Say( "rp-bot: on %s fell off his way at his frame %d: goes on again from frame %d, %.0f from him\n", bot.map,
					ghost.at - ghost.start[ghost.tr], to - ghost.start[ghost.tr], sqrtf( Ghost_D2( &ghost.f[to], me->v.origin )));
				ghost.at = ghost.best_at = ghost.fired = to;
				ghost.passed = Q_min( ghost.passed, to );
				ghost.back = to;
				ghost.back_t = now;
				ghost.hold_until = 0.0;
				ghost.use_t = ghost.ride_t = ghost.wait_t = 0.0;
				ghost.use_e = 0;
				ghost.best_t = now;
				ghost.gave_at = -100;
				plan.n = 0;
				air_t = 0.0;
				i = to;
				d2 = 95.0f * 95.0f;
			}
		}
	}
	/* (a tentacle dying over the way down, c1a4i's three after the rocket
	   has burned them: solid till they sink out of the pit. Watched from
	   the edge till they have gone, 60 s at most, K13 PC dl) */
	if( i >= 0 && d2 <= 96.0f * 96.0f && ghost.tr >= 0 && ghost.back < 0 && ( me->v.flags & FL_ONGROUND ))
	{
		static double sink_t, sink_say;
		int over = 0, to = Ghost_At( i, 1.2f );

		for( int k = svgame.globals->maxClients + 1; k < svgame.numEntities && !over; k++ )
		{
			edict_t *e = &svgame.edicts[k];

			if( e->free || e->v.takedamage != DAMAGE_NO || Q_strcmp( SV_GetString( e->v.classname ), "monster_tentacle" ))
				continue;
			for( int j = i; j <= to && !over; j += 3 )
			{
				float x = ghost.f[j].org[0] - e->v.origin[0], y = ghost.f[j].org[1] - e->v.origin[1];

				over = x * x + y * y < 90.0f * 90.0f && ghost.f[j].org[2] < me->v.origin[2] + 40.0f;
			}
		}
		if( !over || sink_t > now )
			sink_t = 0.0;
		else if( !sink_t )
			sink_t = now;
		if( over && now - sink_t < 60.0 )
		{
			if( sink_say > now || now - sink_say > 70.0 )
			{
				sink_say = now;
				Bot_Say( "rp-bot: on %s waits for the dying tentacles to sink, at his frame %d\n", bot.map, i - ghost.start[ghost.tr] );
			}
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.at = ghost.best_at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* (come in far from where the runner's way begins, dragged off or let
	   down there by the story: waited out as a player must, 45 s at most.
	   c2a3e: the route had the user the moment the user came down with
	   the box, and ran the user under the compactor's wall, K13 PC) */
	if( ghost.tr >= 0 && ghost.back < 0 )
	{
		static double had_load = -1.0;
		const ghostf_t *f0 = &ghost.f[ghost.start[ghost.tr]];
		float fx = f0->org[0] - me->v.origin[0], fy = f0->org[1] - me->v.origin[1], fz = me->v.origin[2] - f0->org[2];

		if( i >= 0 && d2 <= 96.0f * 96.0f )
			had_load = ghost.load_t;
		else if( had_load != ghost.load_t && now - ghost.load_t < 45.0
			&& ( fx * fx + fy * fy > 2000.0f * 2000.0f || ( fx * fx + fy * fy < 40.0f * 40.0f && fz > 60.0f && fz < 400.0f )))
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.at = ghost.best_at = ghost.start[ghost.tr];
			ghost.rt = f0->t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	if( i < 0 || d2 > 96.0f * 96.0f )
	{
		if( ghost.said != 1 )
			Bot_Say( "rp-bot: on %s %.0f units off the runner's track: the route has him\n", bot.map, sqrtf( d2 ));
		ghost.said = 1;
		ghost.off_until = now + 4.0;
		return 0;
	}
	/* at a button of the story: stood before, looked at, pressed till it
	   takes, 90 s at most, as a player does (its cover not open yet, its
	   master not set: c1a0e's motor, 35 s after the user walks in;
	   pressed once on the runner's clock it did nothing, and no cart
	   came) */
	/* (or stopped short of the place with the button in reach: pressed
	   from where the user is. A rail kept the user 24 from the place
	   at c1a0c's airlock, 25 at c1a1b's, the button an arm away, K13
	   PC) */
	if( ghost.f[i].must == 2 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& (( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 14.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 14.0f )
			|| ghost.use_t || ( now - ghost.best_t > 0.5 && Ghost_Reach( me, Ghost_Button( me, &ghost.f[i] )))))
	{
		/* (one button from the first look to its taking: of two in reach
		   first one, then the other was asked, and took was the
		   difference between them, c1a0c's lift, K13 PC) */
		edict_t *b = ghost.use_t && ghost.use_e > 0 && ghost.use_e < svgame.numEntities && !svgame.edicts[ghost.use_e].free
			? &svgame.edicts[ghost.use_e] : Ghost_Button( me, &ghost.f[i] );
		float st = b ? Ghost_ButtonState( b ) : 0.0f;

		if( ghost.use_t && b && ghost.use_e <= 0 )
		{
			ghost.use_e = (int)( b - svgame.edicts );
			ghost.use_state = st;
		}

		if( !ghost.use_t )
		{
			ghost.use_t = now;
			ghost.use_e = b ? (int)( b - svgame.edicts ) : 0;
			ghost.use_next = now + 0.3;
			ghost.use_state = st;
		}
		if( now - ghost.load_t > 0.8 )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			if( b )
			{
				vec3_t c, d;

				for( int x = 0; x < 3; x++ )
					c[x] = ( b->v.absmin[x] + b->v.absmax[x] ) * 0.5f - me->v.origin[x] - me->v.view_ofs[x];
				VectorAngles( c, d );
				ghost.cmd.viewangles[0] = -d[0] < -180.0f ? -d[0] + 360.0f : -d[0];
				ghost.cmd.viewangles[1] = d[1];
			}
			else
				VectorCopy( ghost.f[i].ang, ghost.cmd.viewangles );
			{
				/* stopped at the place, not slid past it (c1a0b's, 70 on) */
				float ya = DEG2RAD( ghost.cmd.viewangles[1] );
				float wx = 5.0f * ( ghost.f[i].org[0] - me->v.origin[0] ) - 0.5f * me->v.velocity[0];
				float wy = 5.0f * ( ghost.f[i].org[1] - me->v.origin[1] ) - 0.5f * me->v.velocity[1];

				if( wx * wx + wy * wy > 40.0f * 40.0f )
				{
					ghost.cmd.forwardmove = bound( -200.0f, wx * cosf( ya ) + wy * sinf( ya ), 200.0f );
					ghost.cmd.sidemove = bound( -200.0f, wx * sinf( ya ) - wy * cosf( ya ), 200.0f );
				}
				/* (nothing there to press: leant on, as a player does with
				   a door that opens to a push, c2a5f's booby-trapped one) */
				if( !b && now - ghost.use_t > 1.0 )
				{
					ghost.cmd.forwardmove = 200.0f;
					ghost.cmd.sidemove = 0.0f;
				}
			}
			if( now >= ghost.use_next )
			{
				ghost.cmd.buttons = IN_USE;
				ghost.use_next = now + 1.0;
			}
			/* (a slow one on its way in is taken, and one the user has just
			   pressed: c1a4e's fan button, pressed as the user passed, was
			   waited out for 15 s, the fan at full speed by then, its
			   blades across the ladder the user climbs next, K13 PC) */
			int going = b && now - ghost.use_t > 0.3 && VectorLength( b->v.velocity ) > 0.1f;

			/* (in already, and by the user a moment ago; or in for good) */
			if( b && b->v.frame == 1.0f && !Q_strcmp( SV_ClassName( b ), "func_button" )
				&& (( ghost_used_t <= now && now - ghost_used_t < 5.0 ) || now - ghost.use_t > 20.0 ))
				going = 1;

			if( going || ( b && st != ghost.use_state ) || ( !b && now - ghost.use_t > 3.0 ) || now - ghost.use_t > ( i <= redo_to ? 5.0 : 90.0 ))
			{
				Bot_Say( "rp-bot: on %s the button at his frame %d %s after %.1f s (for %s)\n", bot.map, i - ghost.start[ghost.tr],
					!b ? "pressed (none found)" : going || st != ghost.use_state ? "took" : "never took", now - ghost.use_t,
					b ? SV_GetString( b->v.target ) : "nothing" );
				press_e = b;
				press_t = now;
				ghost.passed = i;
				ghost.use_t = 0.0;
			}
		}
		else
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
		ghost.at = i;
		ghost.rt = ghost.f[i].t;
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	/* a fight the story waits on (c3a2's four grunts, whose deaths open the
	   scanner's door): what is hostile in sight of here, shot till none has
	   been seen for 2 s, 60 s at most */
	if( ghost.f[i].must == 13 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& ( ghost.use_t || Ghost_D2( &ghost.f[i], me->v.origin ) < 64.0f * 64.0f ))
	{
		if( !Ghost_Boss( me, i, now ))
		{
			ghost.passed = i;
			ghost.use_t = 0.0;
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
		}
		ghost.at = i;
		ghost.rt = ghost.f[i].t;
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	if( !ghost.use_t && i + 1 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && ghost.f[i + 1].must == 23 && i + 1 > ghost.passed && ghost.back < 0
		&& ( me->v.flags & FL_ONGROUND ) && !( ghost.f[i].must && i > ghost.passed ) && Ghost_D2( &ghost.f[i], me->v.origin ) < 40.0f * 40.0f )
	{
		i++;
		plan.n = 0;
		ghost.at = i;
	}
	if( ghost.f[i].must == 23 && i > ghost.passed && ghost.back < 0 && !plan.n && ( ghost.use_t || ghost.at == i ))
	{
		if( Ghost_Push( me, &ghost.f[i], now ))
		{
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		ghost.passed = i;
		ghost.use_t = 0.0;
	}
	/* where somebody is to be led past what must be shot first: the guns and
	   rounds lying by the way taken, as a player does (the dead drop
	   theirs), a straight clear walk there and back to where the user left
	   the track. Without them every gun was empty when c2a5f's guard was
	   held by a slave with 30 health, 1,200 off, K13 PC fv */
	{
		static int    pick_e, pick_i, pick_back;
		static double pick_t, pick_look;
		static vec3_t pick_org;

		if( pick_look > now + 1.0 )
			pick_look = 0.0;
		if( pick_e && ( pick_i != i || pick_t > now || now - pick_t > 14.0 ))
			pick_e = 0;
		if( !pick_e && now >= pick_look && ghost.lead_e <= 0 && foe_i < 0 && !ghost.use_t && !ghost.ride_t && ghost.back < 0 && !plan.n
			&& i > ghost.passed && !ghost.f[i].must && ghost.f[i].ground && ( me->v.flags & FL_ONGROUND ) && !( me->v.flags & FL_DUCKING )
			&& Ghost_Escort( ) && Ghost_D2( &ghost.f[i], me->v.origin ) < 40.0f * 40.0f )
		{
			vec3_t feet;
			float  bd = 1e9f;

			pick_look = now + 0.2;
			VectorCopy( me->v.origin, feet );
			feet[2] += me->v.mins[2];
			for( int j = 1 + svs.maxclients; j < svgame.numEntities; j++ )
			{
				edict_t *w = &svgame.edicts[j];
				int      left = 0;

				for( int k = 0; k < (int)ARRAYSIZE( bot.grab_left ); k++ )
					left |= bot.grab_left[k] == j;
				if( !left && Bot_GrabOk( me, feet, w ) && VectorDistance( w->v.origin, me->v.origin ) < bd )
				{
					bd = VectorDistance( w->v.origin, me->v.origin );
					pick_e = j;
				}
			}
			if( pick_e )
			{
				pick_i = i;
				pick_back = 0;
				pick_t = now;
				VectorCopy( me->v.origin, pick_org );
				bot.grab_left[bot.grab_left_at++ % ARRAYSIZE( bot.grab_left )] = pick_e; // once each
				Bot_Say( "rp-bot: on %s picks up the %s, %.0f off, at his frame %d\n", bot.map, SV_ClassName( &svgame.edicts[pick_e] ), bd,
					i - ghost.start[ghost.tr] );
			}
		}
		if( pick_e )
		{
			edict_t *w = &svgame.edicts[pick_e];
			float    dx, dy, d;

			if( !pick_back && ( w->free || w->v.solid != SOLID_TRIGGER || ( w->v.effects & EF_NODRAW ) || now - pick_t > 5.0 ))
				pick_back = 1;
			dx = ( pick_back ? pick_org[0] : w->v.origin[0] ) - me->v.origin[0];
			dy = ( pick_back ? pick_org[1] : w->v.origin[1] ) - me->v.origin[1];
			d = sqrtf( dx * dx + dy * dy );
			if( !pick_back && d < 10.0f ) // on it and still there: the user is full of it
				pick_back = 1;
			else if( pick_back && d < 16.0f )
				pick_e = 0;
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			if( pick_e && d > 1.0f )
			{
				ghost.cmd.viewangles[0] = 0.0f;
				ghost.cmd.viewangles[1] = RAD2DEG( atan2f( dy, dx ));
				ghost.cmd.forwardmove = d > 60.0f ? 320.0f : 150.0f;
			}
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* no headway for a second and an enemy at arm's length: it stands in the
	   way, and is fought there as one the track names (c3a2c's grunts in
	   the doorway, shuffled before for 30 s with their shells shot at,
	   K13 PC dl) */
	if( foe_i < 0 && !ghost.use_t && !ghost.ride_t && ghost.back < 0 && i > ghost.passed && !ghost.f[i].must && ( me->v.flags & FL_ONGROUND )
		&& now - ghost.best_t > 2.0 && ( now - foe_t > 8.0 || foe_t > now ))
	{
		vec3_t eye;
		int    e;

		VectorAdd( me->v.origin, me->v.view_ofs, eye );
		e = Bot_Enemy( eye );
		/* (what touches the user, though given up on before as one the user
		   could not hit, or another is nearer: a slave stood in c2a5f's
		   way with 30 health left, K13 PC wd) */
		for( int q = 1 + svs.maxclients; q < svgame.numEntities; q++ )
		{
			const edict_t *t = &svgame.edicts[q];

			if( !t->free && ( t->v.flags & FL_MONSTER ) && t->v.solid != SOLID_NOT && t->v.deadflag == DEAD_NO && t->v.health > 0.0f
				&& t->v.takedamage != DAMAGE_NO && !Bot_Friendly( SV_ClassName( t ))
				&& t->v.absmin[0] < me->v.absmax[0] + 12.0f && t->v.absmax[0] > me->v.absmin[0] - 12.0f
				&& t->v.absmin[1] < me->v.absmax[1] + 12.0f && t->v.absmax[1] > me->v.absmin[1] - 12.0f
				&& t->v.absmin[2] < me->v.absmax[2] && t->v.absmax[2] > me->v.absmin[2] )
				e = q;
		}
		if( e && Q_max( fabsf( svgame.edicts[e].v.origin[0] - me->v.origin[0] ), fabsf( svgame.edicts[e].v.origin[1] - me->v.origin[1] )) < 90.0f )
		{
			foe_i = i;
			foe_e = e;
			foe_t = now;
			foe_r = 250.0f;
			plan.n = 0;
			Bot_Say( "rp-bot: on %s a %s bars his way at his frame %d\n", bot.map, SV_ClassName( &svgame.edicts[e] ), i - ghost.start[ghost.tr] );
		}
	}
	/* (and on a map where the user leads somebody, any that would hold the user) */
	if( foe_i < 0 && !ghost.use_t && !ghost.ride_t && ghost.back < 0 && !plan.n && i > ghost.passed && !ghost.f[i].must && ( me->v.flags & FL_ONGROUND )
		&& Ghost_Escort( ) && Ghost_D2( &ghost.f[i], me->v.origin ) < 40.0f * 40.0f )
	{
		vec3_t eye;
		int    e;

		VectorAdd( me->v.origin, me->v.view_ofs, eye );
		e = Bot_Enemy( eye );
		for( int q = 0; e && q < foe_nhad; q++ )
			if( foe_had[q] == e )
				e = 0;

		foe_r = 1200.0f;
		if( e && ( foe_nhad >= (int)ARRAYSIZE( foe_had ) || VectorDistance( svgame.edicts[e].v.origin, me->v.origin ) >= 1000.0f
			|| !Ghost_Holds( SV_ClassName( &svgame.edicts[e] )) || !Ghost_SeesBody( me, eye, &svgame.edicts[e] )))
			e = 0;
		if( e )
			foe_had[foe_nhad++] = e;
		/* (nobody with the user yet: only what the user who will come along
		   would see from the way they take together. All fought as met,
		   the rounds were gone when c2a5f's guard needed them, K13 PC
		   fq, fs) */
		if( e && ghost.lead_e <= 0 && VectorDistance( svgame.edicts[e].v.origin, me->v.origin ) > 500.0f && !Ghost_WillSee( &svgame.edicts[e] ))
			e = 0;
		else if( !e && ( e = Ghost_HisFoe( me )))
			foe_r = 2400.0f;
		if( e )
		{
			foe_i = i;
			foe_e = e;
			foe_t = now;
			Bot_Say( "rp-bot: on %s a %s %.0f off would hold who he leads: fought at his frame %d\n", bot.map, SV_ClassName( &svgame.edicts[e] ),
				VectorDistance( svgame.edicts[e].v.origin, me->v.origin ), i - ghost.start[ghost.tr] );
		}
	}
	/* (begun on the feet only: it took c2a5d's leap from the user in the air) */
	if(( ghost.f[i].must == 8 || foe_i == i ) && i > ghost.passed && ghost.back < 0 && !plan.n && ( ghost.use_t || ( me->v.flags & FL_ONGROUND ) || me->v.waterlevel >= 2 )
		&& ( ghost.use_t || Ghost_D2( &ghost.f[i], me->v.origin ) < 40.0f * 40.0f ))
	{
		static double seen_t;
		vec3_t eye, c, d;
		int    e, fight_grenade = 0;

		VectorAdd( me->v.origin, me->v.view_ofs, eye );
		e = Bot_Enemy( eye );
		if( !ghost.use_t )
		{
			ghost.use_t = seen_t = now;
			fight_at = i;
			Bot_Say( "rp-bot: on %s a fight at his frame %d: %s\n", bot.map, i - ghost.start[ghost.tr], e ? SV_ClassName( &svgame.edicts[e] ) : "none in sight" );
		}
		/* (the one that bars the way, and no other after it: c4a1e's went on
		   29 s, from slave to slave across the cave, K13 PC dr) */
		if( foe_i == i )
		{
			edict_t *f = &svgame.edicts[foe_e];

			e = !f->free && !f->v.deadflag && f->v.health > 0.0f && Ghost_D2( &ghost.f[i], f->v.origin ) < foe_r * foe_r && now - ghost.use_t < ( foe_r > 1000.0f ? 30.0 : 15.0 ) ? foe_e : 0;
			if( !e )
				seen_t = now - 10.0;
		}
		if( e )
			seen_t = now;
		if( now - seen_t > 2.0 || now - ghost.use_t > 60.0 )
		{
			Bot_Say( "rp-bot: on %s the fight over after %.1f s\n", bot.map, now - ghost.use_t );
			ghost.passed = i;
			/* (on a lift already going, its ride next: ridden from here, stood
			   still; the user ran about it for a way on and off its side,
			   c4a1e, K13 PC) */
			if( i + 1 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && ghost.f[i + 1].must == 3 && me->v.groundentity
				&& me->v.groundentity->v.solid == SOLID_BSP && me->v.groundentity->v.movetype == MOVETYPE_PUSH )
			{
				ghost.ride_i = i + 1;
				ghost.ride_t = now;
			}
			ghost.use_t = 0.0;
			/* (a crate to push next: gone to from where the fight ended, for the
			   push finds its own way behind it. Sent first to the place the
			   fight began, the user had the crate itself in the way there,
			   c2a3b, K13 PC ea) */
			for( int q = i + 1; q <= i + 5 && q < ghost.start[ghost.tr] + ghost.len[ghost.tr]; q++ )
				if( ghost.f[q].must == 23 )
				{
					ghost.passed = q - 1;
					ghost.at = ghost.best_at = push_i = q;
					ghost.rt = ghost.f[q].t;
					ghost.best_t = now;
					ghost.on = __LINE__;
					memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
					VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
					return 1;
				}
				else if( ghost.f[q].must && ghost.f[q].must != 8 )
					break;
		}
		else
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			if( e )
			{
				/* (no harm done for 4 s: the rifle is empty, chosen still for
				   the grenades under it: those fired; for 12 s: up to it with
				   the crowbar. c3a2: 60 s of clicks at a grunt, K13 PC) */
				static double hurt_t;
				static int    hurt_e;
				static float  hurt_h;

				if( e != hurt_e || svgame.edicts[e].v.health < hurt_h || hurt_t > now || now - ghost.use_t < 0.1 )
				{
					hurt_e = e;
					hurt_h = svgame.edicts[e].v.health;
					hurt_t = now;
				}
				if( now - bot.arm_t >= 5.0 || bot.arm_t > now )
				{
					/* (far off the crowbar is no use, nor a gun that is empty:
					   each other gun in turn, 3 s of it. 30 s twice at a slave
					   1,200 off, c2a5f, K13 PC fu) */
					if( now - hurt_t > 4.0 && Ghost_D2( &ghost.f[i], svgame.edicts[e].v.origin ) > 600.0f * 600.0f )
					{
						static const struct { int bit; const char *name; } far_w[] = {
							{ 3, "weapon_357\n" }, { 6, "weapon_crossbow\n" }, { 9, "weapon_gauss\n" },
							{ 11, "weapon_hornetgun\n" }, { 4, "weapon_9mmAR\n" }, { 2, "weapon_9mmhandgun\n" }, { 7, "weapon_shotgun\n" },
						};
						static unsigned turn;

						bot.arm_t = now - 2.0;
						for( size_t q = 0; q < ARRAYSIZE( far_w ); q++ )
							if( me->v.weapons & ( 1 << far_w[turn++ % ARRAYSIZE( far_w )].bit ))
							{
								Cbuf_AddText( far_w[( turn - 1 ) % ARRAYSIZE( far_w )].name );
								break;
							}
					}
					else if( now - hurt_t > 12.0 )
					{
						bot.arm_t = now;
						Cbuf_AddText( "weapon_crowbar\n" );
					}
					else
					{
						Bot_Arm( me );
						/* (far off, the pistol or the python: the rifle's
						   shots spread 200 wide at 2,000. An alien grunt on
						   c2a5f's roof had 50 of its health left when the
						   rifle ran dry, and the guard who had seen it came
						   no further, K13 PC fp) */
						if( Ghost_D2( &ghost.f[i], svgame.edicts[e].v.origin ) > 900.0f * 900.0f )
						{
							if( me->v.weapons & ( 1 << 2 ))
								Cbuf_AddText( "weapon_9mmhandgun\n" );
							if( me->v.weapons & ( 1 << 3 ))
								Cbuf_AddText( "weapon_357\n" );
						}
					}
				}
				fight_grenade = now - hurt_t > 4.0 && now - hurt_t <= 12.0 && !Q_stricmp( SV_GetString( me->v.weaponmodel ), "models/p_9mmAR.mdl" );
				VectorAverage( svgame.edicts[e].v.absmin, svgame.edicts[e].v.absmax, c );
				/* (a grunt's middle is its shell, which takes 20 off every
				   shot: 60 s of rifle there did nothing, and c3a2's door
				   waits for both dead. The head, else a limb, in sight) */
				/* (and any whose middle is hidden: only its head shows) */
				if( !Q_strcmp( SV_ClassName( &svgame.edicts[e] ), "monster_alien_grunt" ) || !Ghost_Sees( me, eye, c ))
				{
					static const int part[] = { 1, 3, 6, 7, 4, 5, 2 };
					static double    said_t;
					vec3_t a;
					int    at = 0;

					for( int p = 0; p < (int)ARRAYSIZE( part ); p++ )
						if( Bot_HitboxMid( &svgame.edicts[e], part[p], a ) && Bot_HitsGroup( me, eye, a, &svgame.edicts[e], part[p] ))
						{
							VectorCopy( a, c );
							at = part[p];
							break;
						}
					if( now - said_t > 5.0 || said_t > now )
					{
						said_t = now;
						Bot_Say( "rp-bot: on %s the foe %d at %.0f health, at (%.0f %.0f %.0f), shot in group %d, looks %.0f %.0f, with %s\n", bot.map, e, svgame.edicts[e].v.health,
							svgame.edicts[e].v.origin[0], svgame.edicts[e].v.origin[1], svgame.edicts[e].v.origin[2], at, me->v.v_angle[0], me->v.v_angle[1], SV_GetString( me->v.weaponmodel ));
					}
				}
				VectorSubtract( c, eye, c );
				VectorAngles( c, d );
				ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
				ghost.cmd.viewangles[1] = d[1];
				ghost.cmd.buttons = (int)( now * 8.0 ) & 1 ? ( fight_grenade ? IN_ATTACK2 : IN_ATTACK ) : 0;
				/* (the egon burns only while held, and rests half a second
				   each time it is let go: tapped, a slave stood 15 s of it) */
				if( strstr( SV_GetString( me->v.weaponmodel ), "egon" ))
					ghost.cmd.buttons = IN_ATTACK;
				if( fight_grenade ) // thrown in an arc, 800 a second
					ghost.cmd.viewangles[0] = Q_max( ghost.cmd.viewangles[0] - Q_min( sqrtf( c[0] * c[0] + c[1] * c[1] ) * 0.018f, 25.0f ), -89.0f );
				/* (with only the crowbar the user goes up to it, over floor:
				   stood 60 s across a hall from c2a3c's alien, K13
				   PC) */
				/* (nor any far from the way; one near it and level with it the
				   user goes up to all the same: c2a5f's soldier on the
				   roof, 123 off, the guns empty, was swung at for 30 s from
				   where the user stood, lived, and held the guard later,
				   K13 PC ge) */
				if( !Q_stricmp( SV_GetString( me->v.weaponmodel ), "models/p_crowbar.mdl" )
					&& ( foe_i != i || ( Ghost_D2( &ghost.f[i], svgame.edicts[e].v.origin ) < 130.0f * 130.0f && fabsf( svgame.edicts[e].v.absmin[2] - me->v.absmin[2] ) < 40.0f )) && c[0] * c[0] + c[1] * c[1] > 44.0f * 44.0f
					&& ( me->v.flags & FL_ONGROUND ))
				{
					float  h = sqrtf( c[0] * c[0] + c[1] * c[1] );
					vec3_t a, b;
					trace_t tr;

					VectorSet( a, me->v.origin[0] + c[0] / h * 32.0f, me->v.origin[1] + c[1] / h * 32.0f, me->v.origin[2] + 2.0f );
					VectorCopy( a, b );
					b[2] -= 40.0f;
					tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
					if( tr.startsolid || tr.fraction < 1.0f )
						ghost.cmd.forwardmove = 320.0f;
				}
			}
			/* (on a belt the user walks against it as the user fights, the
			   place kept: stood, it had the user 800 back in 15 s,
			   c4a1d, K13 PC eb) */
			if(( me->v.flags & FL_ONGROUND ) && me->v.groundentity && ( me->v.groundentity->v.flags & FL_CONVEYOR ))
			{
				float bx = ( ghost.f[i].org[0] - me->v.origin[0] ) * 6.0f, by = ( ghost.f[i].org[1] - me->v.origin[1] ) * 6.0f;
				float bh = sqrtf( bx * bx + by * by ), yaw = DEG2RAD( ghost.cmd.viewangles[1] );

				if( bh > 300.0f )
				{
					bx *= 300.0f / bh;
					by *= 300.0f / bh;
				}
				ghost.cmd.forwardmove = bx * cosf( yaw ) + by * sinf( yaw );
				ghost.cmd.sidemove = bx * sinf( yaw ) - by * cosf( yaw );
			}
		}
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	/* a stand till the floor has let the user down to here (10: c2a3e's box
	   over the compactor), or till there is floor at the next place (11:
	   its wall's top, on its way to the user), 60 s at most. 17: the floor
	   seen to come, never one found there (c4a1c's lift, 3 s at each stop:
	   the user stepped off as it left, and stood under it). Stood on a
	   turning floor the user is carried along: from where it has the user
	   to when the user goes on (c3a2c's three rings, each a leap from the
	   one before, K13 PC). 17's place is in its vel when that is set. 22:
	   a turning plate at the place in its vel gone by, just now: the way
	   down past it is clear till the next one (c3a2f, whose plates caught
	   the user in the fall) */
	/* (stood a step before such a place, held off its edge by the steering:
	   at it. c3a2f's plates: 4 s at the frame before, its wait never begun,
	   K13 PC dw) */
	if( ghost.back < 0 && ghost.tr >= 0 && ( me->v.flags & FL_ONGROUND ) && !( ghost.f[i].must && i > ghost.passed )
		&& ( !ghost.use_t || near_q >= 0 ))
		for( int q = i + 1; q <= i + 4 && q < ghost.start[ghost.tr] + ghost.len[ghost.tr]; q++ )
		{
			int k = ghost.f[q].must;

			if( !k || q <= ghost.passed )
				continue;
			/* (once begun it is kept to: waiting renews best_t, so asked
			   again each step it dropped out after one, K13 PC dx) */
			if(( k == 10 || k == 11 || k == 17 || k == 22 || k == 24 ) && ( near_q == q || now - ghost.best_t > 0.3 )
				&& fabsf( ghost.f[q].org[0] - me->v.origin[0] ) < 40.0f && fabsf( ghost.f[q].org[1] - me->v.origin[1] ) < 40.0f
				&& fabsf( ghost.f[q].org[2] - me->v.origin[2] ) < 40.0f )
			{
				i = near_q = q;
				plan.n = 0;
			}
			else
				near_q = -1;
			break;
		}
	if(( ghost.f[i].must == 10 || ghost.f[i].must == 11 || ghost.f[i].must == 17 || ghost.f[i].must == 22 ) && i > ghost.passed && ghost.back < 0 && !plan.n
		/* (at an edge the steering keeps the user 30 off it: c3a2f's, held
		   there 4 s, the last steps are this rule's own) */
		&& ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 40.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 40.0f )))
	{
		int done, turning = ( me->v.flags & FL_ONGROUND ) && me->v.groundentity && fabsf( me->v.groundentity->v.avelocity[1] ) > 5.0f;

		if( !ghost.use_t )
		{
			ghost.use_t = now;
			Bot_Say( "rp-bot: on %s stood at his frame %d till the floor is there\n", bot.map, i - ghost.start[ghost.tr] );
		}
		if( ghost.f[i].must == 10 )
			done = ( me->v.flags & FL_ONGROUND ) && fabsf( ghost.f[i].org[2] - me->v.origin[2] ) < 30.0f;
		else
		{
			vec3_t b;
			trace_t tr;
			/* (a leap to it next: the leap's frame is where the user stands) */
			int    n1 = ghost.f[i + 1].must == 12 ? i + 2 : i + 1;

			vec3_t at;

			VectorCopy( ghost.f[n1].org, at );
			if( ghost.f[i].must == 22 || ( ghost.f[i].must == 17 && fabsf( ghost.f[i].vel[0] ) + fabsf( ghost.f[i].vel[1] ) > 1.0f ))
				VectorCopy( ghost.f[i].vel, at );
			VectorCopy( at, b );
			b[2] -= 24.0f;
			tr = SV_Move( at, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
			done = !tr.startsolid && tr.fraction < 1.0f;
			if( ghost.f[i].must == 22 )
			{
				static int there_i = -1;

				if( done || tr.startsolid )
				{
					there_i = i;
					done = 0;
				}
				else if(( done = there_i == i ))
					there_i = -1;
			}
			if( ghost.f[i].must == 17 )
			{
				static int away_i = -1;

				if( !done )
					away_i = i;
				else if( away_i != i || ( tr.ent && VectorLength( tr.ent->v.velocity ) > ( fabsf( ghost.f[i].vel[0] ) > 1.0f ? 30.0f : 1.0f )))
					done = 0;
				else
					away_i = -1;
			}
		}
		if( done || now - ghost.use_t > 60.0 )
		{
			Bot_Say( "rp-bot: on %s the floor %s after %.1f s\n", bot.map, done ? "there" : "never there", now - ghost.use_t );
			ghost.passed = i;
			ghost.use_t = 0.0;
			/* (a leap marked after it: made from where the floor has the user
			   now. The runner's own place for it is one spot of a turning
			   ring: a plate later, the user walked off its rim there,
			   c3a2c's core, K13 PC fx) */
			if( done && turning && i + 3 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && ghost.f[i + 2].must == 12 )
			{
				VectorCopy( me->v.origin, ghost.f[i + 2].org );
				ghost.at = ghost.best_at = i + 2;
				ghost.rt = ghost.f[i + 2].t;
				ghost.best_t = now;
				if( ghost.fired < i + 2 )
					ghost.fired = i + 2;
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				ghost.cmd.viewangles[1] = ghost.f[i].ang[1];
				ghost.on = __LINE__;
				return 1;
			}
			if( turning )
			{
				int   to = i + 2, end = ghost.start[ghost.tr] + ghost.len[ghost.tr];
				float near2 = 1e9f;

				for( int k = i + 2; k < end && !ghost.f[k].must && ghost.f[k].ground && ghost.f[k].t - ghost.f[i + 2].t < 4.0f; k++ )
				{
					float d2 = Ghost_D2( &ghost.f[k], me->v.origin );

					if( d2 < near2 )
						near2 = d2, to = k;
				}
				if( to < end )
				{
					ghost.at = to;
					ghost.rt = ghost.f[to].t;
					ghost.best_at = to;
					ghost.best_t = now;
					if( ghost.fired < to )
						ghost.fired = to;
				}
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				ghost.cmd.viewangles[1] = ghost.f[i].ang[1];
				ghost.on = __LINE__;
				return 1;
			}
		}
		{
			float ox = ghost.f[i].org[0] - me->v.origin[0], oy = ghost.f[i].org[1] - me->v.origin[1], h = turning ? 0.0f : sqrtf( ox * ox + oy * oy );

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = ghost.f[i].ang[1];
			ghost.cmd.buttons = ghost.f[i].btn & IN_DUCK;
			if( h > 4.0f )
			{
				float yaw = DEG2RAD( ghost.f[i].ang[1] ), s = Q_min( h * 8.0f, 120.0f );

				ghost.cmd.forwardmove = ( ox * cosf( yaw ) + oy * sinf( yaw )) / h * s;
				ghost.cmd.sidemove = ( ox * sinf( yaw ) - oy * cosf( yaw )) / h * s;
			}
			/* (come in at a run: braked against the way, as a player does. Left
			   to slide the user stopped 28 on, off c3a2f's rim, K13 PC
			   dy) */
			if( !turning && ( me->v.flags & FL_ONGROUND ) && me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] > 130.0f * 130.0f )
			{
				float yaw = DEG2RAD( ghost.f[i].ang[1] ), v = sqrtf( me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] );

				ghost.cmd.forwardmove = -( me->v.velocity[0] * cosf( yaw ) + me->v.velocity[1] * sinf( yaw )) / v * 320.0f;
				ghost.cmd.sidemove = -( me->v.velocity[0] * sinf( yaw ) - me->v.velocity[1] * cosf( yaw )) / v * 320.0f;
			}
		}
		ghost.at = i;
		ghost.rt = ghost.f[i].t;
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	/* and a place that kills till the map says not (26, at the frame's vel:
	   Lambda's portal, about two minutes from the coming in): the same
	   wait, 180 s at most. A door is by its shut leaf, this by what
	   hurts there. */
	/* what the last button began, waited out (27: its seconds in vel[0]):
	   c2a2h's launch button counts 40 s down before c2a2g's blast doors
	   open, and the user had gone out after 15, K13 PC ez */
	if( ghost.f[i].must == 27 && i > ghost.passed && ghost.back < 0 && !plan.n && ( ghost.use_t || Ghost_D2( &ghost.f[i], me->v.origin ) < 40.0f * 40.0f ))
	{
		if( !ghost.use_t )
		{
			ghost.use_t = now;
			Bot_Say( "rp-bot: on %s waits for what his button began, %.0f s gone of %.0f\n", bot.map, now - press_t, ghost.f[i].vel[0] );
		}
		if( press_t <= now && now - press_t < ghost.f[i].vel[0] )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		ghost.passed = i;
		ghost.use_t = 0.0;
	}
	/* in water, against something for a second: up (or down) to the height the
	   runner swam at, and across to the user there. c2a3: 47 deeper than
	   the runner the user was inside the tank whose rim the user swam over,
	   K13 PC ez */
	{
		static int    swim_i = -1;
		static double swim_t;

		if( swim_i >= 0 && ( swim_i >= ghost.start[ghost.tr] + ghost.len[ghost.tr] || swim_t > now || now - swim_t > 6.0 || me->v.waterlevel < 2 ))
			swim_i = -1;
		if( swim_i < 0 && me->v.waterlevel >= 2 && ghost.back < 0 && !ghost.use_t && foe_i < 0 && !ghost.f[i].must && now - ghost.best_t > 1.0 && ( now - swim_t > 8.0 || swim_t > now ))
		{
			for( int k = 0; k < 900 && swim_i < 0; k += 6 )
				for( int sg = -1; sg <= 1 && swim_i < 0; sg += 2 )
				{
					int     q = i + k * sg;
					vec3_t  up;
					trace_t t1, t2;

					if( q < ghost.start[ghost.tr] || q >= ghost.start[ghost.tr] + ghost.len[ghost.tr] || ( sg > 0 && k > 300 )
						|| fabsf( ghost.f[q].org[2] - me->v.origin[2] ) < 12.0f || fabsf( ghost.f[q].org[2] - me->v.origin[2] ) > 200.0f )
						continue;
					VectorSet( up, me->v.origin[0], me->v.origin[1], ghost.f[q].org[2] );
					t1 = SV_Move( me->v.origin, me->v.mins, me->v.maxs, up, MOVE_NOMONSTERS, me, false );
					if( t1.startsolid || t1.fraction < 1.0f )
						continue;
					t2 = SV_Move( up, me->v.mins, me->v.maxs, ghost.f[q].org, MOVE_NOMONSTERS, me, false );
					if( t2.startsolid || t2.fraction < 1.0f )
						continue;
					swim_i = q;
					swim_t = now;
					plan.n = 0;
					Bot_Say( "rp-bot: on %s swims %.0f up to the runner's height, to his frame %d\n", bot.map, up[2] - me->v.origin[2], q - ghost.start[ghost.tr] );
				}
			if( swim_i < 0 )
				swim_t = now;
		}
		if( swim_i >= 0 )
		{
			float dx = ghost.f[swim_i].org[0] - me->v.origin[0], dy = ghost.f[swim_i].org[1] - me->v.origin[1], dz = ghost.f[swim_i].org[2] - me->v.origin[2];

			ghost.at = ghost.best_at = swim_i;
			ghost.rt = ghost.f[swim_i].t;
			ghost.best_t = now;
			if( dx * dx + dy * dy < 14.0f * 14.0f && fabsf( dz ) < 14.0f )
				swim_i = -1;
			else
			{
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				ghost.cmd.viewangles[1] = RAD2DEG( atan2f( dy, dx ));
				ghost.cmd.upmove = bound( -300.0f, dz * 10.0f, 300.0f );
				ghost.cmd.forwardmove = fabsf( dz ) < 8.0f ? 200.0f : 0.0f;
				ghost.on = __LINE__;
				return 1;
			}
		}
	}
	/* a door someone else opens (25: its shut leaf at the frame's vel):
	   stood out of their way till it is open, 150 s at most (c3a2d's
	   opens after a talk of 75 s, K13 PC ex). c2a5f's guard opens one
	   from beside it, where Gordon pushed at it, in the place, till the
	   route had the user, K13 PC dv */
	if(( ghost.f[i].must == 25 || ghost.f[i].must == 26 || ghost.f[i].must == 28 ) && i > ghost.passed && ghost.back < 0 && !plan.n && ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 24.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 24.0f )))
	{
		trace_t tr;
		vec3_t  at;
		qboolean kills = ghost.f[i].must == 26;

		VectorCopy( ghost.f[i].vel, at );
		tr = SV_Move( at, me->v.mins, me->v.maxs, at, MOVE_NOMONSTERS, me, false );
		if( kills )
			tr.startsolid = Bot_HurtsAt( at );
		/* (28: till one of the side stands at that place. c2a5f's guard at the
		   gate the user opens: Gordon goes in beside the user then, and is
		   first through it. Behind the user, the user pushed the user on
		   into a corridor 60 wide, and there is no passing the user there,
		   K13 PC fw) */
		if( ghost.f[i].must == 28 )
		{
			tr.startsolid = true;
			for( int k = 1 + svs.maxclients; k < svgame.numEntities; k++ )
			{
				const edict_t *e = &svgame.edicts[k];

				if( !e->free && ( e->v.flags & FL_MONSTER ) && e->v.deadflag == DEAD_NO && Bot_Friendly( SV_ClassName( e ))
					&& fabsf( e->v.origin[0] - at[0] ) < 8.0f && fabsf( e->v.origin[1] - at[1] ) < 8.0f && fabsf( e->v.origin[2] - at[2] ) < 40.0f )
					tr.startsolid = false;
			}
		}
		/* (and the leaf at rest: the place free, it was still swinging, and
		   swept the user off the ledge before c2a5f's boiler, K13 PC
		   fl) */
		for( int k = 1 + svs.maxclients; ghost.f[i].must == 25 && !tr.startsolid && k < svgame.numEntities; k++ )
		{
			const edict_t *e = &svgame.edicts[k];

			if( !e->free && fabsf( e->v.avelocity[1] ) > 1.0f && !Q_strcmp( SV_ClassName( e ), "func_door_rotating" )
				&& at[0] > e->v.absmin[0] - 80.0f && at[0] < e->v.absmax[0] + 80.0f && at[1] > e->v.absmin[1] - 80.0f && at[1] < e->v.absmax[1] + 80.0f
				&& at[2] > e->v.absmin[2] - 80.0f && at[2] < e->v.absmax[2] + 80.0f )
				tr.startsolid = true;
		}
		if( !ghost.use_t )
		{
			ghost.use_t = now;
			Bot_Say( "rp-bot: on %s waits for %s at his frame %d, %s\n", bot.map, kills ? "what kills there" : ghost.f[i].must == 28 ? "his friend's place" : "the door", i - ghost.start[ghost.tr], tr.startsolid ? "shut" : "open" );
		}
		/* (who should be opening it, where the user stands: a taping's log) */
		{
			static double who_t;

			if( bot_fine && ( now - who_t > 5.0 || who_t > now ))
			{
				who_t = now;
				for( int k = 1 + svs.maxclients; k < svgame.numEntities; k++ )
				{
					const edict_t *e = &svgame.edicts[k];

					if( !e->free && ( e->v.flags & FL_MONSTER ) && *SV_GetString( e->v.targetname ) && VectorDistance( e->v.origin, me->v.origin ) < 900.0f )
						Bot_Say( "rp-bot: on %s there: %s %s at (%.0f %.0f %.0f), its goal %.0f, turned %.0f, sequence %d at %.0f, health %.0f, on %s\n", bot.map, SV_ClassName( e ),
							SV_GetString( e->v.targetname ), e->v.origin[0], e->v.origin[1], e->v.origin[2], e->v.ideal_yaw, e->v.angles[1], e->v.sequence, e->v.frame, e->v.health,
							e->v.groundentity ? SV_ClassName( e->v.groundentity ) : "nothing" );
				}
			}
		}
		if( !tr.startsolid || now - ghost.use_t > ( kills ? 180.0 : 150.0 ))
		{
			Bot_Say( "rp-bot: on %s the door %s after %.1f s\n", bot.map, tr.startsolid ? "never opened" : "open", now - ghost.use_t );
			ghost.passed = i;
			ghost.use_t = 0.0;
		}
		else
		{
			float ox = ghost.f[i].org[0] - me->v.origin[0], oy = ghost.f[i].org[1] - me->v.origin[1], h = sqrtf( ox * ox + oy * oy );

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = ghost.f[i].ang[1];
			if( h > 6.0f )
			{
				float yaw = DEG2RAD( ghost.f[i].ang[1] ), s = Q_min( h * 8.0f, 120.0f );

				ghost.cmd.forwardmove = ( ox * cosf( yaw ) + oy * sinf( yaw )) / h * s;
				ghost.cmd.sidemove = ( ox * sinf( yaw ) - oy * cosf( yaw )) / h * s;
			}
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* a press that stamps on the way (24: its middle near the frame's vel,
	   clear of the user crouched once its foot is over vel's height): the
	   user waits before it, ducks as it starts down, for ducking takes
	   0.4 s, and goes as it lifts. c2a4b's belt runs under two of them,
	   0.77 s a stroke; the planner knows no time, and leapt the user over
	   the first into the pit, K13 PC dn */
	if( ghost.f[i].must == 24 && i > ghost.passed && ghost.back < 0 && !plan.n && ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 40.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 40.0f )))
	{
		static double duck_t;
		edict_t *e = NULL;
		float bd = 60.0f * 60.0f, ox, oy, s, yaw = DEG2RAD( ghost.f[i].ang[1] );

		for( int j = svgame.globals->maxClients + 1; j < svgame.numEntities; j++ )
		{
			edict_t *b = &svgame.edicts[j];
			float x, y;

			if( b->free || Q_strcmp( SV_GetString( b->v.classname ), "func_train" ))
				continue;
			x = ( b->v.absmin[0] + b->v.absmax[0] ) * 0.5f - ghost.f[i].vel[0];
			y = ( b->v.absmin[1] + b->v.absmax[1] ) * 0.5f - ghost.f[i].vel[1];
			if( x * x + y * y < bd )
				bd = x * x + y * y, e = b;
		}
		if( !ghost.use_t )
		{
			ghost.use_t = now;
			duck_t = 0.0;
			Bot_Say( "rp-bot: on %s waits before a press: %s\n", bot.map, e ? SV_GetString( e->v.targetname ) : "none here" );
		}
		if( e && !duck_t && e->v.velocity[2] < -1.0f && now - ghost.use_t > 0.1 )
			duck_t = now;
		if( !e || now - ghost.use_t > 20.0 || ( duck_t && ( me->v.flags & FL_DUCKING ) && e->v.velocity[2] > 1.0f && e->v.absmin[2] > ghost.f[i].vel[2] ))
		{
			Bot_Say( "rp-bot: on %s under the press after %.1f s, its foot at %.0f\n", bot.map, now - ghost.use_t, e ? e->v.absmin[2] : 0.0f );
			ghost.passed = i;
			ghost.use_t = 0.0;
		}
		else
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = ghost.f[i].ang[1];
			ghost.cmd.buttons = duck_t ? IN_DUCK : 0;
			ox = ( ghost.f[i].org[0] - me->v.origin[0] ) * 8.0f;
			oy = ( ghost.f[i].org[1] - me->v.origin[1] ) * 8.0f;
			s = sqrtf( ox * ox + oy * oy );
			s = s > 300.0f ? 300.0f / s : 1.0f;
			ghost.cmd.forwardmove = ( ox * cosf( yaw ) + oy * sinf( yaw )) * s;
			ghost.cmd.sidemove = ( ox * sinf( yaw ) - oy * cosf( yaw )) * s;
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* on a floor with next to no grip (19: c2a4a's vat rims, 40 wide, 5 %
	   friction; the runner skipped over them at 300 a second, and a slip
	   off the line there was the end of it): crept from place to place, the
	   whole push always spent on the speed the user should not have. 20:
	   from there a run to the edge (its vel's x, y) and the leap to the
	   next */
	if( ghost.back < 0 && !plan.n )
	{
		static int   ice_run = -1;
		static float ice_v[2];
		static double grip_t; // the last moment the floor had grip
		static int   ice_g;
		int        k = i, end = ghost.start[ghost.tr] + ghost.len[ghost.tr];

		while( k < end && k < i + 120 && !( ghost.f[k].must && k > ghost.passed ))
			k++;
		if( k < end && k < i + 120 && ( ghost.f[k].must == 19 || ghost.f[k].must == 20 )
			&& Ghost_D2( &ghost.f[k], me->v.origin ) < ( ice_run == k || ( ghost.passed >= 0 && ( ghost.f[ghost.passed].must == 19 || ghost.f[ghost.passed].must == 20 )) ? 180.0f * 180.0f : 34.0f * 34.0f )
			&& fabsf( ghost.f[k].org[2] - me->v.origin[2] ) < 70.0f )
		{
			const ghostf_t *w = &ghost.f[k];
			float dx = w->org[0] - me->v.origin[0], dy = w->org[1] - me->v.origin[1], d = sqrtf( dx * dx + dy * dy ), wx, wy, h;
			const float *v = me->v.velocity;
			int   jump = 0;

			if( ice_run != k && d < 11.0f && v[0] * v[0] + v[1] * v[1] < 35.0f * 35.0f && ( me->v.flags & FL_ONGROUND ))
			{
				if( w->must == 20 )
					ice_run = k;
				else
					ghost.passed = k;
			}
			if( ice_run == k )
			{
				float ex = w->vel[0] - w->org[0], ey = w->vel[1] - w->org[1], el = sqrtf( ex * ex + ey * ey ) + 0.01f, a;

				ex /= el, ey /= el;
				a = v[1] * ex - v[0] * ey + ( ex * -dy + ey * dx ) * 2.0f; // aside of the line, and going aside
				/* (130 at most: with grip the user would land on the rim at 320) */
				h = bound( -200.0f, ( 130.0f - v[0] * ex - v[1] * ey ) * 8.0f, 200.0f );
				wx = ex * h + ey * a, wy = ey * h - ex * a;
				if( -dx * ex - dy * ey >= el || !( me->v.flags & FL_ONGROUND ))
				{
					/* (no key down as the user leaves the floor: one step of
					   holding back in the air took 99 of the 149, K13
					   PC) */
					jump = 1;
					wx = wy = 0.0f;
					ice_run = -1;
					ghost.passed = k;
					Bot_Say( "rp-bot: on %s leaps the gap at %.0f a second\n", bot.map, sqrtf( v[0] * v[0] + v[1] * v[1] ));
				}
			}
			else
			{
				/* (in the air the keys brake the user at once, on the ice
				   hardly: the leap's speed is let go there) */
				float s = ( me->v.flags & FL_ONGROUND ? Q_min( 85.0f, sqrtf( 220.0f * d )) : Q_min( 200.0f, d * 8.0f )) / ( d + 0.01f );

				wx = dx * s - v[0], wy = dy * s - v[1];
			}
			h = sqrtf( wx * wx + wy * wy );
			/* (a floor that changed the speed by 25 in a step has grip: there
			   only as much as is wanted; all of it threw the user to and
			   fro on the spot, c2a4a's first edge, K13 PC) */
			if( grip_t > now || jump || !( me->v.flags & FL_ONGROUND ))
				grip_t = 0.0;
			else if( ice_g && ( v[0] - ice_v[0] ) * ( v[0] - ice_v[0] ) + ( v[1] - ice_v[1] ) * ( v[1] - ice_v[1] ) > 25.0f * 25.0f )
				grip_t = now;
			ice_g = ( me->v.flags & FL_ONGROUND ) ? 1 : 0;
			ice_v[0] = v[0];
			ice_v[1] = v[1];
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = w->ang[1];
			if( h > 6.0f )
			{
				float yaw = DEG2RAD( w->ang[1] );

				if( now - grip_t < 0.4 )
				{
					/* (walked at the wanted speed, as any floor is) */
					wx = ice_run == k ? ( w->vel[0] - w->org[0] ) : dx;
					wy = ice_run == k ? ( w->vel[1] - w->org[1] ) : dy;
					h = sqrtf( wx * wx + wy * wy ) + 0.01f;
					wx *= ( ice_run == k ? 150.0f : Q_min( 150.0f, h * 8.0f )) / 320.0f;
					wy *= ( ice_run == k ? 150.0f : Q_min( 150.0f, h * 8.0f )) / 320.0f;
				}
				ghost.cmd.forwardmove = ( wx * cosf( yaw ) + wy * sinf( yaw )) / h * 320.0f;
				ghost.cmd.sidemove = ( wx * sinf( yaw ) - wy * cosf( yaw )) / h * 320.0f;
			}
			if( jump )
				ghost.cmd.buttons = IN_JUMP;
			else if( !( me->v.flags & FL_ONGROUND ) && ghost.passed >= 0 && ghost.f[ghost.passed].must == 20 )
				ghost.cmd.buttons |= IN_DUCK; // (tucked: 18 higher over the edge)
			ghost.at = ghost.passed == k ? k + 1 : k;
			ghost.rt = ghost.f[ghost.at].t;
			ghost.best_at = ghost.at;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* a grate over the ladder the user climbs: looked up at and
	   struck, as a player does (c2a4d's, c1a4d's: hung under it,
	   K13 PC) */
	/* (and one a wind holds the user up against: c1a4e's boards over its fan) */
	static double wind_t;

	if( wind_t > now )
		wind_t = 0.0;
	if( me->v.basevelocity[2] > 100.0f && !( me->v.flags & FL_ONGROUND ))
		wind_t = now;
	int blown = now - wind_t < 1.0 && !( me->v.flags & FL_ONGROUND ) && me->v.movetype == MOVETYPE_WALK && fabsf( me->v.velocity[2] ) < 60.0f;

	if(( me->v.movetype == MOVETYPE_FLY || blown ) && ghost.back < 0 )
	{
		static double grate_t, said_t;
		vec3_t  up;
		trace_t tr;

		VectorCopy( me->v.origin, up );
		up[2] += 20.0f;
		tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, up, MOVE_NOMONSTERS, me, false );
		if( grate_t > now || said_t > now )
			grate_t = said_t = 0.0;
		if( tr.fraction < 1.0f && Ghost_Breaks( tr.ent ))
		{
			if( now - said_t > 25.0 )
			{
				said_t = grate_t = now;
				Bot_Say( "rp-bot: on %s a grate over his %s: struck\n", bot.map, blown ? "head" : "ladder" );
				Cbuf_AddText( "weapon_crowbar\n" );
			}
			if( now - grate_t < 15.0 )
			{
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
				ghost.cmd.viewangles[0] = -89.0f;
				if( blown )
				{
					/* (the nearest of the board itself, for one board after another) */
					vec3_t ey, p, d;

					VectorAdd( me->v.origin, me->v.view_ofs, ey );
					for( int a = 0; a < 3; a++ )
						p[a] = a == 2 ? ( tr.ent->v.absmin[2] + tr.ent->v.absmax[2] ) * 0.5f : bound( tr.ent->v.absmin[a] + 5.0f, ey[a], tr.ent->v.absmax[a] - 5.0f );
					VectorSubtract( p, ey, d );
					ghost.cmd.viewangles[0] = -RAD2DEG( atan2f( d[2], sqrtf( d[0] * d[0] + d[1] * d[1] )));
					ghost.cmd.viewangles[1] = RAD2DEG( atan2f( d[1], d[0] ));
				}
				ghost.cmd.buttons = IN_ATTACK;
				plan.n = 0;
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
		}
	}
	/* a thing of the story's to break (c2a1a's pump grate, by the feet under
	   the water; c2a3e's in the compactor's floor): the one nearest to
	   where the user looks there, struck till it is gone, 25 s at most */
	if( ghost.f[i].must == 9 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 20.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 20.0f )))
	{
		static double dry_t = -10.0;
		vec3_t   eye, at, fw, c, d;
		edict_t *b = NULL;
		float    bd = 72.0f;

		AngleVectors( ghost.f[i].ang, fw, NULL, NULL );
		VectorCopy( ghost.f[i].org, eye );
		eye[2] += ( ghost.f[i].btn & IN_DUCK ) ? 12.0f : 28.0f;
		/* (as far off as the place's vel says: c2a3b's crate from the ledge
		   over it, c2a5f's glass over the hangar door) */
		VectorMA( eye, ghost.f[i].vel[0] > 1.0f ? ghost.f[i].vel[0] : 32.0f, fw, at );
		if( !ghost.use_t )
			ghost.use_e = 0;
		for( int j = 1; j < svgame.numEntities; j++ )
		{
			edict_t *e = &svgame.edicts[j];
			float s = 0.0f;

			if( !Ghost_Breaks( e ) || e->v.solid == SOLID_NOT || ( ghost.use_e && j != ghost.use_e ))
				continue;
			for( int x = 0; x < 3; x++ )
			{
				float q = bound( e->v.absmin[x], at[x], e->v.absmax[x] ) - at[x];
				s += q * q;
			}
			if( sqrtf( s ) < bd )
			{
				bd = sqrtf( s );
				b = e;
			}
		}
		if( !ghost.use_t )
		{
			ghost.use_t = now;
			ghost.use_e = b ? NUM_FOR_EDICT( b ) : 0;
			Bot_Say( "rp-bot: on %s a thing to break at his frame %d: %s, health %.0f\n", bot.map, i - ghost.start[ghost.tr],
				b ? SV_GetString( b->v.classname ) : "gone already", b ? b->v.health : 0.0f );
		}
		if( !b || now - ghost.use_t > 25.0
			/* (far off, and the user has no gun: gone on, broken when the user is there) */
			|| ( ghost.f[i].vel[0] > 1.0f && ( now - ghost.use_t > 10.0 || !( me->v.weapons & ( 1 << 2 | 1 << 3 | 1 << 4 | 1 << 6 | 1 << 7 )))))
		{
			Bot_Say( "rp-bot: on %s %s after %.1f s\n", bot.map, b ? "never broken" : "broken", now - ghost.use_t );
			ghost.passed = i;
			ghost.use_t = 0.0;
			ghost.use_e = 0;
		}
		memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
		VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
		if( b )
		{
			float ox = ghost.f[i].org[0] - me->v.origin[0], oy = ghost.f[i].org[1] - me->v.origin[1], h = sqrtf( ox * ox + oy * oy );

			for( int x = 0; x < 3; x++ )
			{
				float e = me->v.origin[x] + me->v.view_ofs[x], in = ( b->v.absmax[x] - b->v.absmin[x] ) * 0.5f;

				if( in > 4.0f )
					in = 4.0f;
				c[x] = bound( b->v.absmin[x] + in, e, b->v.absmax[x] - in ) - e;
			}
			/* (another breakable thing before it: that one first, not 25 s
			   of blows it takes for the one behind, c2a1's crate, K13 PC) */
			{
				vec3_t  ey, to;
				trace_t w;

				VectorAdd( me->v.origin, me->v.view_ofs, ey );
				VectorAdd( ey, c, to );
				w = SV_Move( ey, vec3_origin, vec3_origin, to, MOVE_NORMAL, me, false );
				/* (no harm done in 2 s: said what the blow meets, and the thing that
				   stands there taken instead, or another by the user that the
				   crowbar reaches. c2a1's crates, 25 s of blows at one behind
				   the other, K13 PC dy) */
				{
					static double hit_t;
					static float  hit_h;
					static int    hit_e;

					if( hit_e != ghost.use_e || hit_h != b->v.health || hit_t > now || hit_t < ghost.use_t )
					{
						hit_e = ghost.use_e;
						hit_h = b->v.health;
						hit_t = now;
					}
					if( now - hit_t > 2.0 )
					{
						int   o = 0;
						float od = 30.0f;

						for( int j = svgame.globals->maxClients + 1; j < svgame.numEntities; j++ )
						{
							edict_t *e = &svgame.edicts[j];
							float s = 0.0f;

							if( j == ghost.use_e || !Ghost_Breaks( e ) || e->v.solid == SOLID_NOT )
								continue;
							for( int x = 0; x < 3; x++ )
							{
								float q = bound( e->v.absmin[x], ey[x], e->v.absmax[x] ) - ey[x];
								s += q * q;
							}
							if( sqrtf( s ) < od )
							{
								od = sqrtf( s );
								o = j;
							}
						}
						Bot_Say( "rp-bot: on %s no harm done with %s, %.0f from his eye, the blow meets %s at %.2f: %s\n", bot.map,
							SV_GetString( me->v.weaponmodel ), VectorLength( c ), w.ent ? SV_ClassName( w.ent ) : "nothing", w.fraction,
							o ? "a nearer one first" : "on with it" );
						hit_t = now;
						if( o )
							ghost.use_e = o;
						else
							dry_t = now; // what the user holds is empty: the best loaded gun
					}
				}
				if( w.ent && w.ent != b && Ghost_Breaks( w.ent ) && now - ghost.use_t > 1.5 )
				{
					Bot_Say( "rp-bot: on %s a %s stands before it: broken first\n", bot.map, SV_GetString( w.ent->v.classname ));
					ghost.use_e = NUM_FOR_EDICT( w.ent );
				}
			}
			/* (the crowbar where only it breaks the thing) */
			if( dry_t <= now && now - dry_t < 6.0 && !( b->v.spawnflags & 256 ))
			{
				if( now - bot.arm_t > 5.0 || bot.arm_t > now )
					Bot_Arm( me );
			}
			else
				Ghost_Hold( me, b, b->v.spawnflags & 256 ? 0.0f : VectorLength( c ), now );
			VectorAngles( c, d );
			ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
			ghost.cmd.viewangles[1] = d[1];
			ghost.cmd.buttons = IN_ATTACK | ( ghost.f[i].btn & IN_DUCK );
			if( h > 4.0f )
			{
				/* kept on the place */
				float yaw = DEG2RAD( d[1] ), s = Q_min( h * 8.0f, 120.0f );

				ghost.cmd.forwardmove = ( ox * cosf( yaw ) + oy * sinf( yaw )) / h * s;
				ghost.cmd.sidemove = ( ox * sinf( yaw ) - oy * cosf( yaw )) / h * s;
			}
		}
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	/* a wheel (momentary_rot_button): held with use, as it turns only
	   while held, till it has stopped at its end (0.7 s still after it
	   moved), 20 s at most */
	if( ghost.f[i].must == 6 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 20.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 20.0f )))
	{
		static double turned_t;
		edict_t *w = NULL;
		vec3_t   c, d;
		float    wd = 128.0f;

		for( int j = 1; j < svgame.numEntities; j++ )
		{
			edict_t *b = &svgame.edicts[j];

			if( b->free || Q_strcmp( SV_GetString( b->v.classname ), "momentary_rot_button" ))
				continue;
			for( int x = 0; x < 3; x++ )
				d[x] = ( b->v.absmin[x] + b->v.absmax[x] ) * 0.5f - me->v.origin[x] - me->v.view_ofs[x];
			if( VectorLength( d ) < wd )
			{
				wd = VectorLength( d );
				w = b;
				VectorCopy( d, c );
			}
		}
		if( !ghost.use_t )
		{
			ghost.use_t = turned_t = now;
			ghost.use_state = w ? Ghost_ButtonState( w ) : 0.0f;
			ghost.use_e = 0;
		}
		if( w && fabsf( Ghost_ButtonState( w ) - ghost.use_state ) > 0.05f )
		{
			ghost.use_state = Ghost_ButtonState( w );
			ghost.use_e = 1;
			turned_t = now;
		}
		if( !w || now - ghost.use_t > 20.0 || ( ghost.use_e && now - turned_t > 0.7 ) || now - turned_t > 6.0 )
		{
			Bot_Say( "rp-bot: on %s the wheel at his frame %d %s after %.1f s\n", bot.map, i - ghost.start[ghost.tr],
				!w ? "not found" : ghost.use_e ? "turned" : "never turned", now - ghost.use_t );
			ghost.passed = i;
			ghost.use_t = 0.0;
			ghost.use_e = 0;
		}
		memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
		if( w )
		{
			VectorAngles( c, d );
			ghost.cmd.viewangles[0] = -d[0] < -180.0f ? -d[0] + 360.0f : -d[0];
			ghost.cmd.viewangles[1] = d[1];
			if( ghost.use_t && wd > 40.0f )
				ghost.cmd.forwardmove = 60.0f;
			if( ghost.use_t )
				ghost.cmd.buttons = IN_USE;
		}
		ghost.at = i;
		ghost.rt = ghost.f[i].t;
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	/* a drop onto a thing that goes by below (c4a1a's rocks, 1,700 under the
	   stalk's top): stood till one will be under the landing when the
	   user gets there, by its own speed and the flight's time; 120 s at
	   most */
	if( ghost.f[i].must == 16 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& ( ghost.use_t || ( Ghost_D2( &ghost.f[i], me->v.origin ) < 40.0f * 40.0f && fabsf( ghost.f[i].org[2] - me->v.origin[2] ) < 14.0f )))
	{
		int   end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, l = i + 1, go = 0;
		float t, near = 1e30f;

		while( l < end && ghost.f[l].ground )
			l++;
		while( l < end && !ghost.f[l].ground )
			l++;
		t = g_t( l ) - g_t( i );
		if( !ghost.use_t )
		{
			ghost.use_t = now;
			Bot_Say( "rp-bot: on %s waits for a rock to be under (%.0f %.0f %.0f) in %.1f s\n", bot.map, ghost.f[l].org[0], ghost.f[l].org[1], ghost.f[l].org[2], t );
		}
		for( int j = 1; j < svgame.numEntities && !go; j++ )
		{
			edict_t *e = &svgame.edicts[j];
			float   dx, dy, d;

			if( e->free || e->v.solid != SOLID_BSP || e->v.movetype != MOVETYPE_PUSH || VectorLength( e->v.velocity ) < 10.0f
				|| fabsf( e->v.absmax[2] + 32.0f - ghost.f[l].org[2] ) > 24.0f )
				continue;
			dx = ( e->v.absmin[0] + e->v.absmax[0] ) * 0.5f + e->v.velocity[0] * t - ghost.f[l].org[0];
			dy = ( e->v.absmin[1] + e->v.absmax[1] ) * 0.5f + e->v.velocity[1] * t - ghost.f[l].org[1];
			d = sqrtf( dx * dx + dy * dy );
			near = Q_min( near, d );
			go = d < 45.0f;
		}
		if( !go && now - ghost.use_t < 120.0 )
		{
			float ox = ghost.f[i].org[0] - me->v.origin[0], oy = ghost.f[i].org[1] - me->v.origin[1], h = sqrtf( ox * ox + oy * oy );

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = RAD2DEG( atan2f( oy, ox ));
			if( h > 4.0f )
				ghost.cmd.forwardmove = Q_min( h * 8.0f, 150.0f );
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		Bot_Say( "rp-bot: on %s %s after %.1f s (%.0f off its middle)\n", bot.map, go ? "a rock on its way under: down" : "no rock came", now - ghost.use_t, near );
		ghost.passed = i;
		ghost.use_t = 0.0;
	}
	/* a thing to shoot (the place in the frame's speed): c2a4d's door opens
	   when the coil beside its window is hit. 4 s of fire. Stopped short
	   of the place with the thing in plain sight: from where the user is */
	if( !ghost.use_t && ghost.back < 0 && now - ghost.best_t > 1.5 )
		for( int k9 = i; k9 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && k9 < i + 25; k9++ )
		{
			vec3_t  e9;
			trace_t t9;

			if( !ghost.f[k9].must || k9 <= ghost.passed )
				continue;
			if( ghost.f[k9].must != 15 || Ghost_D2( &ghost.f[k9], me->v.origin ) > 100.0f * 100.0f )
				break;
			VectorAdd( me->v.origin, me->v.view_ofs, e9 );
			t9 = SV_Move( e9, vec3_origin, vec3_origin, ghost.f[k9].vel, MOVE_NOMONSTERS, me, false );
			if( t9.fraction > 0.93f )
			{
				i = k9;
				ghost.use_t = now;
				plan.n = 0;
				Bot_Arm( me );
				Bot_Say( "rp-bot: on %s shoots at (%.0f %.0f %.0f) from %.0f short\n", bot.map, ghost.f[i].vel[0], ghost.f[i].vel[1], ghost.f[i].vel[2],
					sqrtf( Ghost_D2( &ghost.f[i], me->v.origin )));
			}
			break;
		}
	if( ghost.f[i].must == 15 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 20.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 20.0f )))
	{
		if( !ghost.use_t )
		{
			ghost.use_t = now;
			Bot_Arm( me );
			Bot_Say( "rp-bot: on %s shoots at (%.0f %.0f %.0f)\n", bot.map, ghost.f[i].vel[0], ghost.f[i].vel[1], ghost.f[i].vel[2] );
		}
		/* (a glass there is shot till it breaks, as a player does: c2a4d's
		   door opens by it, and with a houndeye in the line 4 s of fire
		   left it whole and the door shut, K13 PC ey) */
		int whole = 0;

		for( int b = 1; b < svgame.numEntities && now - ghost.use_t >= 4.0 && !whole; b++ )
		{
			const edict_t *e = &svgame.edicts[b];

			whole = SV_IsValidEdict( e ) && e->v.solid == SOLID_BSP && !Q_strcmp( SV_ClassName( e ), "func_breakable" );
			for( int x = 0; x < 3 && whole; x++ )
				whole = ghost.f[i].vel[x] > e->v.absmin[x] - 2.0f && ghost.f[i].vel[x] < e->v.absmax[x] + 2.0f;
		}
		if( now - ghost.use_t < ( whole ? 15.0 : 4.0 ))
		{
			vec3_t c, d;

			for( int x = 0; x < 3; x++ )
				c[x] = ghost.f[i].vel[x] - me->v.origin[x] - me->v.view_ofs[x];
			VectorAngles( c, d );
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[0] = -d[0] < -180.0f ? -d[0] + 360.0f : -d[0];
			ghost.cmd.viewangles[1] = d[1];
			ghost.cmd.buttons = now - ghost.use_t > 1.2 && (int)( now * 4.0 ) & 1 ? IN_ATTACK : 0;
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		Bot_Say( "rp-bot: on %s shot at it %.1f s: %s\n", bot.map, now - ghost.use_t, whole ? "still whole" : "done" );
		ghost.passed = i;
		ghost.use_t = 0.0;
	}
	/* off a moving train over its side (21): a run at the rail the way its vel
	   says and a crouch-jump. The runner slipped out by a gap 16 wide,
	   c2a3's; held to the places the user was pushed at the rail beside it
	   till the train had gone over the end with the user, K13 PC */
	{
		static double off_t;
		static int    off_i = -1;

		if( off_t > now || now - off_t > 1.5 )
			off_i = -1;
		if( off_i < 0 && ghost.f[i].must == 21 && i > ghost.passed && ghost.back < 0 && ( me->v.flags & FL_ONGROUND ))
		{
			off_i = i;
			off_t = now;
			plan.n = 0;
			Bot_Say( "rp-bot: on %s off the train over its side\n", bot.map );
		}
		if( off_i >= 0 )
		{
			double s = now - off_t;

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = RAD2DEG( atan2f( ghost.f[off_i].vel[1], ghost.f[off_i].vel[0] ));
			ghost.cmd.forwardmove = 320.0f;
			ghost.cmd.buttons = IN_FORWARD | ( s > 0.12 && s < 0.2 ? IN_JUMP : 0 ) | ( s > 0.18 && s < 0.9 ? IN_DUCK : 0 );
			ghost.passed = off_i;
			ghost.at = Q_max( off_i, ghost.at );
			ghost.rt = ghost.f[ghost.at].t;
			ghost.best_at = ghost.at;
			ghost.best_t = now;
			ghost.on = __LINE__;
			if( s > 0.9 )
				off_i = -1;
			return 1;
		}
	}
	/* stood on a train where the runner stood on it: the place on it kept, not
	   the place ahead steered at. That is the train's front edge and its
	   sides: c2a3's ran the user 36 aside, and past the leap off it */
	/* (a floor that says it moves and doesn't is no ride: c2a4e's machine
	   keeps its speed when it has stopped, and the user stood on it 5
	   minutes, K13 PC ek) */
	{
		static const edict_t *ride_e;
		static vec3_t         ride_o;
		static double         ride_seen;

		if( ride_seen > now || now - ride_seen > 1.0 || ride_e != me->v.groundentity )
		{
			ride_moves = ride_e != me->v.groundentity || ride_seen > now
				|| ( me->v.groundentity && VectorDistance( ride_o, me->v.groundentity->v.origin ) > 10.0f );
			ride_e = me->v.groundentity;
			ride_seen = now;
			if( ride_e )
				VectorCopy( ride_e->v.origin, ride_o );
		}
	}
	if( ride_moves && ghost.back < 0 && !plan.n && !ghost.f[i].must && ghost.f[i].ground && !( ghost.f[i].btn & ( IN_FORWARD | IN_JUMP | IN_USE | IN_ATTACK ))
		&& ( me->v.flags & FL_ONGROUND ) && me->v.groundentity && me->v.waterlevel < 2
		&& me->v.groundentity->v.velocity[0] * me->v.groundentity->v.velocity[0] + me->v.groundentity->v.velocity[1] * me->v.groundentity->v.velocity[1] > 40.0f * 40.0f )
	{
		const ghostf_t *n0 = &ghost.f[Q_min( i + 6, ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1 )];
		const float *tv = me->v.groundentity->v.velocity;
		float dt = n0->t - ghost.f[i].t, tl = sqrtf( tv[0] * tv[0] + tv[1] * tv[1] ), gx = 0.0f, gy = 0.0f;

		if( dt > 0.001f )
		{
			gx = ( n0->org[0] - ghost.f[i].org[0] ) / dt - tv[0];
			gy = ( n0->org[1] - ghost.f[i].org[1] ) / dt - tv[1];
		}
		if( dt > 0.001f && !n0->must && n0->ground && !( n0->btn & ( IN_FORWARD | IN_JUMP )) && fabsf(( gx * tv[0] + gy * tv[1] ) / tl ) < 110.0f && fabsf(( gx * tv[1] - gy * tv[0] ) / tl ) < 260.0f && Ghost_D2( &ghost.f[i], me->v.origin ) < 60.0f * 60.0f )
		{
			/* (across the train's way only: along it, its clock is not the
			   user's; it sways on a bend, up to 190 a second across, c2a3,
			   K13 PC) */
			float ox = ghost.f[i].org[0] - me->v.origin[0], oy = ghost.f[i].org[1] - me->v.origin[1];
			float a = ( oy * tv[0] - ox * tv[1] ) / tl, yaw = DEG2RAD( ghost.f[i].ang[1] ), s = fabsf( a ) > 8.0f ? ( a > 0.0f ? 150.0f : -150.0f ) : 0.0f; // (the floor's friction holds anything under 100)
			float wx = -tv[1] / tl * s - me->v.velocity[0], wy = tv[0] / tl * s - me->v.velocity[1];

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = ghost.f[i].ang[1];
			if( s != 0.0f || me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] > 20.0f * 20.0f )
			{
				ghost.cmd.forwardmove = wx * cosf( yaw ) + wy * sinf( yaw );
				ghost.cmd.sidemove = wx * sinf( yaw ) - wy * cosf( yaw );
			}
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.best_at = i;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* carried round on a turning floor to where the next frame is (18):
	   the user steps on where it comes past the user and stands, as a
	   player does; steered after places it had already carried the
	   user from, the user went in between two of its plates (c3a2f's
	   ring, K13 PC) */
	if( ghost.back < 0 && !plan.n && ( me->v.flags & FL_ONGROUND ) && me->v.groundentity
		&& VectorLength( me->v.groundentity->v.avelocity ) > 1.0f )
	{
		static double ring_t;
		int end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, k = i;

		while( k < end && k < i + 25 && !( ghost.f[k].must && k > ghost.passed ))
			k++;
		if( k < end && ghost.f[k].must == 18 && k > ghost.passed )
		{
			const float *to = ghost.f[k + 1].org;
			float vx = me->v.velocity[0], vy = me->v.velocity[1];
			/* (how near is there: 70, or what its vel's x says) */
			float r9 = ghost.f[k].vel[0] > 1.0f ? ghost.f[k].vel[0] : 70.0f;

			if( ghost.use_t != ring_t || !ring_t )
			{
				ring_t = ghost.use_t = now;
				Bot_Say( "rp-bot: on %s carried round from (%.0f %.0f) to (%.0f %.0f)\n", bot.map, me->v.origin[0], me->v.origin[1], to[0], to[1] );
			}
			if( now - ring_t > 40.0 || ( fabsf( to[0] - me->v.origin[0] ) < r9 && fabsf( to[1] - me->v.origin[1] ) < r9 ))
			{
				Bot_Say( "rp-bot: on %s there after %.1f s, at (%.0f %.0f)\n", bot.map, now - ring_t, me->v.origin[0], me->v.origin[1] );
				ghost.passed = k;
				ghost.at = i = k + 1;
				ghost.use_t = ring_t = 0.0;
			}
			else
			{
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				ghost.cmd.viewangles[1] = ghost.f[k].ang[1];
				if( vx * vx + vy * vy > 30.0f * 30.0f )
				{
					float yaw = DEG2RAD( ghost.f[k].ang[1] );

					ghost.cmd.forwardmove = -( vx * cosf( yaw ) + vy * sinf( yaw ));
					ghost.cmd.sidemove = -( vx * sinf( yaw ) - vy * cosf( yaw ));
				}
				ghost.at = k;
				ghost.rt = ghost.f[k].t;
				ghost.best_t = now;
				ghost.best_at = k;
				ghost.on = __LINE__;
				return 1;
			}
		}
	}
	/* the mortar's table: its two wheels turned to the place given (in the
	   frame's speed), fired, till what stands there is down */
	if( ghost.f[i].must == 14 && i > ghost.passed && ghost.back < 0 && !plan.n
		&& ( ghost.use_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 20.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 20.0f )))
	{
		if( Ghost_Mortar( me, i, now ))
		{
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		ghost.passed = i;
		ghost.use_t = 0.0;
	}
	/* a person to bring: asked, led, waited for (Ghost_Lead) */
	if( ghost.lead_s == 1 || ghost.lead_s == 2 )
		i = ghost.at;
	if( lead_again >= 0 && ghost.back < 0 )
	{
		if( lead_again < ghost.start[ghost.tr] || abs( i - lead_again ) > 60 )
			lead_again = -1;
		else
		{
			ghost.at = lead_again;
			if( Ghost_Lead( me, lead_again, now ))
				return 1;
			lead_again = -1;
		}
	}
	if( ghost.f[i].must == 4 && i > ghost.passed && ghost.back < 0
		&& ( ghost.lead_t || ( fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 24.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 24.0f )))
	{
		plan.n = 0;
		ghost.at = i;
		ghost.rt = ghost.f[i].t;
		if( Ghost_Lead( me, i, now ))
			return 1;
		ghost.passed = i;
		ghost.fired = i;
		ghost.best_at = i;
		ghost.best_t = now;
	}
	/* (never far ahead of the user: a player looks back for who the user leads) */
	if( ghost.lead_s == 3 && ghost.lead_e > 0 && ghost.lead_e < svgame.numEntities && !svgame.edicts[ghost.lead_e].free
		&& svgame.edicts[ghost.lead_e].v.deadflag == DEAD_NO && ( me->v.flags & FL_ONGROUND ))
	{
		const edict_t *s = &svgame.edicts[ghost.lead_e];
		float dx = s->v.origin[0] - me->v.origin[0], dy = s->v.origin[1] - me->v.origin[1], q = sqrtf( dx * dx + dy * dy );
		int   say = 0, ahead = 0;

		/* (gone on ahead of the user, along the way they are to go: gone after,
		   not waited for. c2a5f's guard ran on at two slaves, Gordon stood
		   till the user had come back, and the user was killed there: the
		   game over, loaded again, K13 PC fz) */
		if( q >= 130.0f )
		{
			int   kb = i, end = Q_min( i + 400, ghost.start[ghost.tr] + ghost.len[ghost.tr] );
			float bd = 160.0f * 160.0f;

			for( int k = Q_max( ghost.start[ghost.tr], i - 200 ); k < end; k++ )
			{
				float d2 = Ghost_D2( &ghost.f[k], s->v.origin );

				if( k > i && ghost.f[k].must == 4 )
					break;
				if( d2 < bd && fabsf( ghost.f[k].org[2] - s->v.origin[2] ) < 90.0f )
					bd = d2, kb = k;
			}
			ahead = kb > i + 6;
		}
		if( q < 130.0f || ahead )
			ghost.lead_h = 0.0;
		/* (kept closer once the user has stopped: the user comes straight
		   at Gordon or by the map's own nodes, and round a corner has
		   neither) */
		else if( q > ( rev_n ? 160.0f : 220.0f ) && !ghost.lead_h )
		{
			ghost.lead_h = lead_bt = now;
			lead_bq = q;
			VectorCopy( s->v.origin, lead_was );
		}
		/* (walking, but no nearer for 20 s: to and fro on one spot. c2a5f's
		   guard, waited for 500 s, K13 PC er) */
		if( ghost.lead_h && ( q < lead_bq - 16.0f || lead_bt > now ))
		{
			lead_bq = q;
			lead_bt = now;
		}
		if( ghost.lead_h && now - lead_st >= 3.0 )
		{
			lead_st = now;
			say = 1;
			Bot_Say( "rp-bot: on %s who he leads: %.0f off at (%.0f %.0f %.0f), going %.0f %.0f, its goal %.0f, sequence %d\n", bot.map, q,
				s->v.origin[0], s->v.origin[1], s->v.origin[2], s->v.velocity[0], s->v.velocity[1], s->v.ideal_yaw, s->v.sequence );
			for( int j = 1; bot_fine > 0 && j < svgame.numEntities; j++ )
			{
				const edict_t *a = &svgame.edicts[j];

				if( !a->free && a != s && (( a->v.deadflag == DEAD_NO && a->v.health > 0.0f && Ghost_Holds( SV_GetString( a->v.classname )))
					|| ( a->v.solid != SOLID_NOT && a->v.solid != SOLID_TRIGGER && a->v.solid != SOLID_BSP && VectorDistance( a->v.origin, s->v.origin ) < 250.0f )))
					Bot_Say( "rp-bot: on %s near him or hunted: %s %d, dead %d, at (%.0f %.0f %.0f)\n", bot.map, SV_GetString( a->v.classname ), j, a->v.deadflag, a->v.origin[0], a->v.origin[1], a->v.origin[2] );
			}
		}
		if( lead_st > now )
			lead_st = 0.0;
		/* (still walking, the user is coming, however far behind: waited for. A
		   second press of the use key tells the user to stay: c2a4e's
		   scientist, on the way and 202 off, was asked again, and stayed,
		   K13 PC em) */
		if( ghost.lead_h && VectorDistance( lead_was, s->v.origin ) > 32.0f )
		{
			VectorCopy( s->v.origin, lead_was );
			ghost.lead_h = now;
		}
		/* (12 s and still far: the user isn't coming. The use key asks and lets
		   go by turns, and which it was can't be seen; so back to where the
		   user was asked, while the user is still there, and asked again.
		   c2a4e's scientist, left 2,556 behind, K13 PC dy) */
		if( ghost.lead_h && ( now - ghost.lead_h >= 12.0 || now - lead_bt >= 20.0 ) && ghost.lead_n < 8 && rev_n < 8 && lead_i >= ghost.start[ghost.tr] && lead_i <= i )
		{
			int k = i;

			for( int j = i; j >= lead_i; j-- )
				if( Ghost_D2( &ghost.f[j], s->v.origin ) < Ghost_D2( &ghost.f[k], s->v.origin ))
					k = j;
			Bot_Say( "rp-bot: on %s who he leads stays behind, %.0f off at (%.0f %.0f %.0f): back to his frame %d to ask again\n", bot.map, q,
				s->v.origin[0], s->v.origin[1], s->v.origin[2], k - ghost.start[ghost.tr] );
			rev_to = k;
			rev_ask = rev_n > 0 && VectorDistance( rev_o, s->v.origin ) < 60.0f;
			rev_n++;
			VectorCopy( s->v.origin, rev_o );
			rev_at = i;
			rev_t = ghost.best_t = now;
			ghost.lead_h = 0.0;
			ghost.on = __LINE__;
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			return 1;
		}
		if( ghost.lead_h && now - ghost.lead_h < 12.0 )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = RAD2DEG( atan2f( dy, dx ));
			if( say && bot_fine > 0 )
			{
				ghost.cmd.viewangles[0] = -RAD2DEG( atan2f( s->v.origin[2] + 40.0f - me->v.origin[2] - me->v.view_ofs[2], q ));
				ghost.cmd.impulse = 103; // the game's own word on what the user is at (ReportAIState), in a test told to say more
			}
			ghost.at = i;
			ghost.rt = ghost.f[i].t;
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* (begun from the place before it, at the lift's edge: the lift's own
	   place is its far end, never come to by walking, c1a1c, K13 PC;
	   never while that place is a button still to press: c1a0c's
	   elevator was stood in 150 s, its button not pressed, K13 PC) */
	if( i + 1 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && ( ghost.f[i + 1].must == 3 || ghost.f[i + 1].must == 5 || ghost.f[i + 1].must == 7 ) && i + 1 > ghost.passed && ghost.back < 0
		&& !( ghost.f[i].must && i > ghost.passed )
		&& fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 40.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 40.0f )
		i++;
	if( ghost.ride_t && ghost.ride_i > ghost.passed )
		i = ghost.ride_i; // begun: seen through (40 off its edge the track had the user back, off it, c1a1c, K13 PC)
	if(( ghost.f[i].must == 3 || ghost.f[i].must == 5 || ghost.f[i].must == 7 ) && i > ghost.passed && ghost.back < 0 )
	{
		ghost.ride_i = i;
		plan.n = 0;
		ghost.at = i;
		ghost.rt = ghost.f[i].t;
		if( ghost.f[i].must == 7 ? Ghost_Cross( me, i, now ) : ghost.f[i].must == 5 ? Ghost_Train( me, &ghost.f[i], now ) : Ghost_Ride( me, &ghost.f[i], now ))
			return 1;
		ghost.passed = i;
		if( ghost.fired < i )
			ghost.fired = i;
	}
	/* a plan being made: its moves, to the place it reaches; then the
	   runner's path followed on from there */
	if( plan.n )
	{
		/* (at a place where something is to be done the user stops, as a
		   player does: c1a0c's lift button was reached at 330 a second,
		   passed, and the user fell from the far rail, K13 PC) */
		static double brake_t;
		int last = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1;

		/* (a leap down to a ring, must 22 before it: the user brakes with the
		   feet on it and not in the air. c3a2f: landed, the user ran on
		   across it and off its inside, K13 PC ge) */
		int down = plan.goal - 2 < ghost.start[ghost.tr] || plan.goal > last || ghost.f[plan.goal - 2].must != 22 || ( me->v.flags & FL_ONGROUND );

		if( brake_t > now )
			brake_t = 0.0;
		if( down && plan.at < plan.n && plan.goal <= last && ( ghost.f[plan.goal].must || ( plan.goal < last && ghost.f[plan.goal + 1].must ))
			&& Ghost_D2( &ghost.f[plan.goal], me->v.origin ) < 40.0f * 40.0f )
			plan.at = plan.n;
		if( plan.at < plan.n )
		{
			brake_t = now;
			ghost.cmd = plan.cmd[plan.at++];
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		if( down && plan.goal <= last && ( ghost.f[plan.goal].must || ( plan.goal < last && ghost.f[plan.goal + 1].must ))
			&& now - brake_t < 0.4 && me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] > 50.0f * 50.0f )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = RAD2DEG( atan2f( me->v.velocity[1], me->v.velocity[0] ));
			ghost.cmd.forwardmove = -320.0f;
			ghost.cmd.buttons = IN_BACK | ( me->v.flags & FL_DUCKING ? IN_DUCK : 0 );
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		/* (its moves given and still in the air: steered to the place till
		   the user is down, then judged) */
		if( !( me->v.flags & FL_ONGROUND ) && me->v.movetype == MOVETYPE_WALK && me->v.waterlevel < 2 && !plan_again
			&& now - brake_t < 1.5 && plan.goal <= last && ghost.f[plan.goal].ground && me->v.origin[2] > ghost.f[plan.goal].org[2] - 40.0f )
		{
			float wx = ghost.f[plan.goal].org[0] - me->v.origin[0], wy = ghost.f[plan.goal].org[1] - me->v.origin[1];

			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[1] = RAD2DEG( atan2f( wy, wx ));
			ghost.cmd.buttons = ( me->v.flags & FL_DUCKING ) ? IN_DUCK : 0;
			if( wx * wx + wy * wy > 12.0f * 12.0f )
			{
				ghost.cmd.forwardmove = 320.0f;
				ghost.cmd.buttons |= IN_FORWARD;
			}
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		plan.n = 0;
		if( plan_again )
		{
			/* stepped back: run in the same way the user stopped at the same
			   place each time (c1a2's vent, x 688); tried anew from here */
			plan_again = 0;
			ghost.best_at = i;
			ghost.best_t = now - 0.7;
			plan.next_t = 0.0;
		}
		else if( Ghost_D2( &ghost.f[plan.goal], me->v.origin ) < 48.0f * 48.0f && plan.goal > ghost.at )
		{
			ghost.at = i = plan.goal;
			ghost.rt = ghost.f[i].t;
			ghost.best_at = i;
			ghost.best_t = now;
			if( ghost.fired < i )
				ghost.fired = i; // the presses on the way there are done
			ghost.said = 0;
		}
		else if( plan.goal > ghost.at && plan.goal <= last )
		{
			/* ended short of it: on from the nearest of the runner's places on
			   the way, not from where the plan began (c3a2d: 50 short of
			   the place, the user was judged 111 off the one the user
			   had left) */
			float near2 = Ghost_D2( &ghost.f[ghost.at], me->v.origin );
			int   to = -1;

			for( int k = ghost.at + 1; k <= plan.goal; k++ )
			{
				float d9 = Ghost_D2( &ghost.f[k], me->v.origin );

				if( ghost.f[k].must && k > ghost.passed )
					break;
				if( d9 < near2 && ghost.f[k].ground )
					near2 = d9, to = k;
			}
			if( to >= 0 && near2 < 80.0f * 80.0f )
			{
				ghost.at = i = to;
				ghost.rt = ghost.f[i].t;
				ghost.best_at = i;
				ghost.best_t = now;
				if( ghost.fired < i )
					ghost.fired = i;
			}
		}
	}
	/* off the lift just ridden by a leap: from where it has set the user down
	   when that is near enough (a plate that turns under the user,
	   c4a1e's: 43 from the leap's place, the user stood on it till it
	   went down again, K13 PC ev); and gone down with it again, it is
	   ridden again */
	if( ghost.back < 0 && !plan.n && i == ghost.passed && ghost.f[i].must == 3 && i + 1 < ghost.start[ghost.tr] + ghost.len[ghost.tr] && ( me->v.flags & FL_ONGROUND ))
	{
		float up = ghost.f[i].org[2] - me->v.origin[2];

		if( ghost.f[i + 1].must == 12 && Ghost_D2( &ghost.f[i], me->v.origin ) < 48.0f * 48.0f )
			i++;
		else if( up > 100.0f && fabsf( ghost.f[i].org[0] - me->v.origin[0] ) < 96.0f && fabsf( ghost.f[i].org[1] - me->v.origin[1] ) < 96.0f
			&& Bot_OnMover( me ))
		{
			Bot_Say( "rp-bot: on %s down again with the lift, %.0f under his frame %d: ridden again\n", bot.map, up, i - ghost.start[ghost.tr] );
			ghost.passed = i - 1;
			ghost.ride_t = 0.0;
		}
	}
	/* a leap marked on a ladder: off it backwards with jump, as a player
	   does (c3a2c's: walking off it only climbed down again, K13 PC) */
	if( ghost.f[i].must == 12 && i > ghost.passed && ghost.back < 0 && me->v.movetype == MOVETYPE_FLY
		&& Ghost_D2( &ghost.f[i], me->v.origin ) < 24.0f * 24.0f )
	{
		memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
		ghost.cmd.viewangles[1] = RAD2DEG( atan2f( ghost.f[i + 1].org[1] - me->v.origin[1], ghost.f[i + 1].org[0] - me->v.origin[0] ));
		if( !( me->v.oldbuttons & IN_JUMP ))
		{
			ghost.cmd.buttons = IN_JUMP;
			ghost.passed = i;
			plan.n = 0;
			offlad_t = now;
			offlad_at = i + 1;
			Bot_Say( "rp-bot: on %s jumped off the ladder at (%.0f %.0f %.0f)\n", bot.map, me->v.origin[0], me->v.origin[1], me->v.origin[2] );
		}
		ghost.at = i + 1;
		ghost.rt = ghost.f[i + 1].t;
		ghost.best_t = now;
		ghost.on = __LINE__;
		return 1;
	}
	/* a jump of the runner's coming up (within 0.25 s), or a place marked
	   for a long jump (12): the leap made sure of, 3 looks at most */
	if( ghost.back < 0 && !ghost.wait_t && !plan.n && ( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2 && now - ghost.load_t > 0.7 )
	{
		static int leap_j = -1, looks;
		int end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, j = -1, l = -1, lng = 0;

		if( ghost.f[i].must == 12 && i > ghost.passed && i < end && Ghost_D2( &ghost.f[i], me->v.origin ) < 48.0f * 48.0f )
		{
			j = i;
			l = i + 1;
			lng = 1;
		}
		else
			for( int q = Q_max( i - 2, ghost.fired + 1 ); q <= end && j < 0 && g_t( q ) - g_t( i ) < 0.25f; q++ )
				if( q > ghost.start[ghost.tr] && ( ghost.f[q].btn & IN_JUMP ) && !( ghost.f[q - 1].btn & IN_JUMP ))
				{
					int a = q + 1, m = q;

					while( a < end && ghost.f[a].ground && g_t( a ) - g_t( q ) < 0.15f )
						a++;
					m = a;
					while( a < end && !ghost.f[a].ground && !ghost.f[a].must && g_t( a ) - g_t( q ) < 4.0f
						&& Ghost_D2( &ghost.f[a + 1], ghost.f[a].org ) < 100.0f * 100.0f )
						a++;
					if(( ghost.f[a].ground || ( a < end && Ghost_D2( &ghost.f[a + 1], ghost.f[a].org ) >= 100.0f * 100.0f )) && g_t( a ) - g_t( m ) > 0.2f )
					{
						j = q;
						l = a;
					}
					break;
				}
		static double hold_t;

		/* (not past a place where the user has a thing to do first: a step
		   short of the top of c4a1a's stalk the user leapt with no rock
		   under the user, the wait for one a frame further on, K13 PC cz) */
		for( int q = i; q <= j; q++ )
			if( q > ghost.passed && ghost.f[q].must && ghost.f[q].must != 1 && ghost.f[q].must != 12 && ghost.f[q].must != 20 )
				j = -1;
		if( j >= 0 && j != leap_j )
		{
			leap_j = j;
			looks = 0;
			hold_t = now;
		}
		/* (the landing a lift or a turning plate not there, or on its way: the
		   leap held till it stands, 45 s at most. c4a1e: jumped for a
		   plate that was passing, the user hit its side) */
		int timed = 0;

		plan_sink = 0;
		/* (already waited for at the drop, must 16: a moving rock comes under
		   the user while the user is in the air, so it is not there yet
		   as the user jumps; held for it, the user hopped off c4a1a's
		   stalk, K13 PC) */
		for( int q = Q_max( ghost.start[ghost.tr], j - 30 ); j >= 0 && q <= j; q++ )
			timed |= ghost.f[q].must == 16;
		if( j >= 0 && !timed && now - hold_t < 45.0 && ghost.f[l].ground )
		{
			const ghostf_t *lf = &ghost.f[l];
			vec3_t  a, b, lo, hi;
			trace_t tr;
			float   h = lf->vz < 20.0f ? 18.0f : 36.0f;

			VectorSet( lo, -16.0f, -16.0f, -h );
			VectorSet( hi, 16.0f, 16.0f, h );
			VectorCopy( lf->org, a );
			VectorCopy( lf->org, b );
			a[2] += 8.0f;
			b[2] -= 72.0f;
			tr = SV_Move( a, lo, hi, b, MOVE_NOMONSTERS, me, false );
			/* (one that will be there as the user lands: each moving floor
			   asked for the spot of it that comes round to the landing
			   in the leap's time, as a player judges it by eye. c4a1a's
			   turning rock is never still, K13 PC) */
			int   soon = 0;
			float fly = bound( 0.3f, lf->t - ghost.f[i].t, 4.0f );

			/* (from the jump, not from where the runner stood waiting before
			   it: c4a1e's plate judged 0.8 s too far on, the user went
			   under it, K13 PC dm) */
			if( !lng )
				fly = bound( 0.3f, lf->t - ghost.f[j].t + sqrtf( Ghost_D2( &ghost.f[j], me->v.origin )) / 270.0f, 4.0f );

			for( int q = svgame.globals->maxClients + 1; q < svgame.numEntities && !soon; q++ )
			{
				edict_t *e = &svgame.edicts[q];
				vec3_t  c, d;
				trace_t t2;
				float   w;

				if( e->free || e->v.solid != SOLID_BSP || ( VectorLength( e->v.velocity ) <= 8.0f && fabsf( e->v.avelocity[1] ) <= 1.0f ))
					continue;
				if( lf->org[0] < e->v.absmin[0] - 300.0f || lf->org[0] > e->v.absmax[0] + 300.0f || lf->org[1] < e->v.absmin[1] - 300.0f || lf->org[1] > e->v.absmax[1] + 300.0f )
					continue;
				VectorCopy( lf->org, c );
				if( fabsf( e->v.avelocity[1] ) > 1.0f )
				{
					w = DEG2RAD( -e->v.avelocity[1] * fly );
					VectorSubtract( lf->org, e->v.origin, d );
					c[0] = e->v.origin[0] + d[0] * cosf( w ) - d[1] * sinf( w );
					c[1] = e->v.origin[1] + d[0] * sinf( w ) + d[1] * cosf( w );
				}
				/* (one coming down to it: all but down as the user jumps, for
				   the user is over its rim 0.2 s on) */
				int   sinks = e->v.velocity[2] < -8.0f && fabsf( e->v.velocity[0] ) + fabsf( e->v.velocity[1] ) < 8.0f;

				VectorMA( c, sinks ? -0.2f : -fly, e->v.velocity, c );
				VectorCopy( c, d );
				c[2] += sinks ? 16.0f : 40.0f;
				d[2] -= 24.0f;
				t2 = SV_Move( c, lo, hi, d, MOVE_NOMONSTERS, me, false );
				soon = !t2.startsolid && t2.fraction < 1.0f && t2.ent == e;
				if( soon && sinks )
					plan_sink = q;
			}
			/* (a leap down once a plate has gone by, must 22, to a ring that
			   goes up and down: made for where it will be as the user
			   lands, not only as it passes the runner's height. c3a2f: a
			   moment late, it was refused, and the plate came round again,
			   K13 PC gc) */
			if( !soon && lng && lf->must != 22 && j > ghost.start[ghost.tr] && ghost.f[j - 1].must == 22 )
			{
				vec3_t  c, d;
				trace_t t2;
				float   grav = sv_gravity.value > 0.0f ? sv_gravity.value : 800.0f;
				float   t9 = 0.15f + ( 268.0f + sqrtf( Q_max( 0.0f, 268.0f * 268.0f + 2.0f * grav * ( me->v.origin[2] - lf->org[2] )))) / grav;

				VectorCopy( lf->org, c );
				VectorCopy( lf->org, d );
				c[2] += 60.0f;
				d[2] -= 110.0f;
				t2 = SV_Move( c, lo, hi, d, MOVE_NOMONSTERS, me, false );
				if( !t2.startsolid && t2.fraction < 1.0f && t2.ent && NUM_FOR_EDICT( t2.ent ) > 0 )
				{
					float zf = t2.endpos[2] + t2.ent->v.velocity[2] * t9 - lf->org[2];

					if( zf > -62.0f && zf < 10.0f )
					{
						soon = 1;
						plan_sink = NUM_FOR_EDICT( t2.ent );
					}
				}
				if( !soon && now - hold_t > 0.5 )
				{
					Bot_Say( "rp-bot: on %s the ring too far off (%.0f): the plate waited for again\n", bot.map, t2.endpos[2] - lf->org[2] );
					ghost.passed = j - 3;
					ghost.at = ghost.best_at = j - 2;
					ghost.fired = Q_min( ghost.fired, j - 2 );
					ghost.rt = ghost.f[j - 2].t;
					ghost.best_t = now;
					leap_j = -1;
					memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
					VectorCopy( ghost.f[j].ang, ghost.cmd.viewangles );
					ghost.on = __LINE__;
					return 1;
				}
			}
			/* (said to move, but in one place for a second: at rest against
			   something, its speed never taken off it. c2a2h's train, waited
			   for 45 s four times over, K13 PC ev) */
			static const edict_t *rest_e;
			static vec3_t rest_o, rest_a;
			static double rest_t;

			if( tr.ent != rest_e || rest_t > now || ( tr.ent && ( !VectorCompare( rest_o, tr.ent->v.origin ) || !VectorCompare( rest_a, tr.ent->v.angles ))))
			{
				rest_e = tr.ent;
				rest_t = now;
				if( tr.ent )
				{
					VectorCopy( tr.ent->v.origin, rest_o );
					VectorCopy( tr.ent->v.angles, rest_a );
				}
			}
			if( soon || ( tr.ent && !tr.startsolid && tr.fraction < 1.0f && now - rest_t > 1.0 ))
				timed = 1;
			/* (the landing inside it as well, a lift on its way up through
			   the place: c4a1e's plate hit side on, K13 PC dp) */
			else if(( !tr.startsolid && tr.fraction >= 1.0f ) || ( tr.ent && ( VectorLength( tr.ent->v.velocity ) > 8.0f || VectorLength( tr.ent->v.avelocity ) > 1.0f )))
			{
				static double said_t;
				float ya = DEG2RAD( ghost.f[j].ang[1] ), vx = me->v.velocity[0], vy = me->v.velocity[1];

				if( now - said_t > 10.0 || said_t > now )
				{
					said_t = now;
					Bot_Say( "rp-bot: on %s the leap at his frame %d held: its landing %s\n", bot.map, j - ghost.start[ghost.tr],
						tr.fraction >= 1.0f ? "isn't there" : "is moving" );
				}
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				VectorCopy( ghost.f[j].ang, ghost.cmd.viewangles );
				ghost.cmd.forwardmove = -( vx * cosf( ya ) + vy * sinf( ya ));
				ghost.cmd.sidemove = -( vx * sinf( ya ) - vy * cosf( ya ));
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
		}
		if( j >= 0 && looks < ( lng ? 40 : 3 ) && ( lng || !Plan_HopNeedless( me, j )))
		{
			int ok = Plan_Leap( me, l, lng && ghost.f[l].ground && Bot_LongJump( ), now ); // (into a teleport the plain one first)

			/* (a flight of the runner's no plain jump makes, kicked on or
			   steered round in the air: the long jump tried for its landing) */
			if( !ok && !lng && Bot_LongJump( ))
				ok = Plan_Leap( me, l, 1, now );
			/* (and the plain one where the long jump flies past it:
			   c4a1f's second rock, 640 off and 250 down, K13 PC) */
			else if( !ok && lng && Bot_LongJump( ))
				ok = Plan_Leap( me, l, 0, now );

			looks++;
			if( ok )
			{
				ghost.fired = Q_max( ghost.fired, j );
				if( lng )
					ghost.passed = j;
				ghost.cmd = plan.cmd[plan.at++];
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
			if( lng && looks >= 40 )
			{
				Bot_Say( "rp-bot: on %s no leap found at his frame %d (the module %s)\n", bot.map, j - ghost.start[ghost.tr], Bot_LongJump( ) ? "on" : "missing" );
				ghost.passed = j;
			}
			else if( lng )
			{
				/* (stood at the place meanwhile, never run on over the edge) */
				float ox = ghost.f[i].org[0] - me->v.origin[0], oy = ghost.f[i].org[1] - me->v.origin[1], h = sqrtf( ox * ox + oy * oy );

				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				ghost.cmd.viewangles[1] = RAD2DEG( atan2f( oy, ox ));
				if( h > 4.0f )
					ghost.cmd.forwardmove = Q_min( h * 8.0f, 150.0f );
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
		}
	}
	/* a pane or a grate over a ledge the user is to crouch-jump through:
	   broken first, from the floor. The user jumped at c1a2c's vent
	   grate, whole, till the route had the user (frame 226, its sill 46
	   up, K13 PC np13) */
	if( ghost.back < 0 && !ghost.wait_t && !plan.n && now - ghost.best_t > 0.25 && ( me->v.flags & FL_ONGROUND ))
	{
		edict_t *p = Ghost_Pane( me, i, now );

		if( p )
		{
			vec3_t c, d;

			for( int x = 0; x < 3; x++ )
			{
				float eye = me->v.origin[x] + me->v.view_ofs[x], in = Q_min( 8.0f, ( p->v.absmax[x] - p->v.absmin[x] ) * 0.5f );

				c[x] = bound( p->v.absmin[x] + in, eye, p->v.absmax[x] - in ) - eye;
			}
			Ghost_Hold( me, p, VectorLength( c ), now );
			VectorAngles( c, d );
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
			ghost.cmd.viewangles[1] = d[1];
			ghost.cmd.forwardmove = 100.0f;
			ghost.cmd.buttons = IN_ATTACK | (( me->v.flags & FL_DUCKING ) ? IN_DUCK : 0 );
			ghost.best_t = now - 0.3;
			ghost.on = __LINE__;
			return 1;
		}
	}
	/* where the runner stood at the track's end, a second or more, the user
	   waited for the way on: waited there too, 90 s at most, no move looked
	   for (c4a1's portal opens 20 s after its third button; looking for one
	   the user leapt off the spot, out of the portal, K13 PC) */
	{
		static double stand_t;
		static int    stand_i = -1;
		int           end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1, from = end;

		while( from > ghost.start[ghost.tr] && g_t( end ) - g_t( from ) < 1.0f )
			from--;
		if( i >= from && !plan.n && ghost.back < 0 && d2 < 64.0f * 64.0f && g_t( end ) - g_t( from ) >= 1.0f
			&& Ghost_D2( &ghost.f[from], ghost.f[end].org ) < 4.0f * 4.0f )
		{
			if( stand_i != end || stand_t > now )
			{
				stand_i = end;
				stand_t = now;
				Bot_Say( "rp-bot: on %s stood where the runner waited at the end\n", bot.map );
			}
			if( now - stand_t < 90.0 )
				ghost.best_t = now;
			/* (what the way on may wait for, said: the buttons still to
			   press, the trains and where each is) */
			{
				static double what_t;

				if( what_t > now || now - what_t > 15.0 )
				{
					what_t = now;
					for( int k = svgame.globals->maxClients + 1, said = 0; k < svgame.numEntities && said < 12; k++ )
					{
						edict_t    *e = &svgame.edicts[k];
						const char *c;

						if( e->free || !e->v.classname )
							continue;
						c = SV_ClassName( e );
						if( Q_strcmp( c, "func_button" ) && Q_strcmp( c, "func_tracktrain" ))
							continue;
						said++;
						Bot_Say( "rp-bot: on %s still here: %s %s at (%.0f %.0f %.0f), moving %.0f\n", bot.map, c, SV_GetString( e->v.targetname ),
							( e->v.absmin[0] + e->v.absmax[0] ) * 0.5f, ( e->v.absmin[1] + e->v.absmax[1] ) * 0.5f, ( e->v.absmin[2] + e->v.absmax[2] ) * 0.5f,
							VectorLength( e->v.velocity ));
					}
				}
			}
		}
	}
	/* no way on for 0.6 s, standing or on a ladder: a normal player's
	   moves tried in the game's own physics (Plan_Find); at one place 5
	   times at most, then the rules below and the route */
	if( two.on && ( ghost.back >= 0 || ghost.wait_t || plan.n || abs( i - two.i ) > 12 ))
		two.on = 0;
	if( two.on )
	{
		int r = Two_Look( me, now );

		if( r )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			if( r == 2 )
				ghost.cmd = plan.cmd[plan.at++];
			else
			{
				ghost.cmd.viewangles[1] = me->v.v_angle[1];
				ghost.cmd.buttons = ( me->v.flags & FL_DUCKING ) ? IN_DUCK : 0;
			}
			ghost.best_t = r == 2 ? now : ghost.best_t + ( now - two_was );
			two_was = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	two_was = now;
	if( ghost.back < 0 && !ghost.wait_t && i <= ghost.best_at + 2 && now - ghost.best_t > 0.6 && now >= plan.next_t && now - ghost_break_t > 0.4
		&& (( me->v.flags & FL_ONGROUND ) || me->v.movetype == MOVETYPE_FLY || me->v.waterlevel >= 2 ))
	{
		static int plan_i = -1, plan_tries;

		if( plan_i < 0 || abs( i - plan_i ) > 30 )
			plan_tries = 0;
		plan_i = i;
		if( plan_tries < (( me->v.flags & FL_DUCKING ) ? 14 : 5 )) // (c1a2's sloped vent stops the user dead at four places)
		{
			plan_tries++;
			if( Plan_Find( me, i, now ))
			{
				ghost.cmd = plan.cmd[plan.at++];
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
			/* (twice none: two moves together) */
			if(( plan_tries == 2 || plan_tries == 5 ) && ( me->v.flags & FL_ONGROUND ))
			{
				plan.n = 0;
				plan_again = 0;
				Two_Start( me, i, now );
			}
		}
	}
	/* no way on for 1.5 s: the use key, as a player tries a door or a
	   button the runner found open (c1a0d's frame 22,877, K13 PC) */
	if( i <= ghost.best_at + 2 && now - ghost.best_t > 1.5 && now - ghost.best_t < 1.6 && !ghost.wait_t )
		ghost_use = 1; // given with this look's move below
	/* no way on for 2 s within 3 s of the runner's play after a jump of the
	   user's: the jump missed (a vent's mouth, a ledge, 10 off the
	   runner's line at the top: c1a0's tram, frame 5,261, K13 PC); as a
	   player does, back to a second before it and again, 3 tries a jump */
	if( i <= ghost.best_at + 2 && now - ghost.best_t > 2.0 && !ghost.wait_t && ghost.back < 0 && !Bot_OnMover( me )) // (not while a lift has the user)
	{
		int j = i, b, made = 0;

		while( j > ghost.start[ghost.tr] && g_t( i ) - g_t( j ) < 3.0f
			&& !(( ghost.f[j].btn & IN_JUMP ) && !( ghost.f[j - 1].btn & IN_JUMP )))
			j--;
		/* (down past the runner's landing, and no floor on the way back: the
		   jump was made, and what stops the user is something else. A
		   controller fought on c4a1e's far ledge had the user run back into
		   the pit the user had crossed, K13 PC ei, ek) */
		for( b = j + 3; b < i && !ghost.f[b].ground; b++ )
			;
		if( b < i && ( me->v.flags & FL_ONGROUND ) && Ghost_D2( &ghost.f[i], me->v.origin ) < 48.0f * 48.0f && !Ghost_FloorTo( me, ghost.f[j].org ))
			made = 1;
		if( !made && j > ghost.start[ghost.tr] && !ghost.f[j].soft && g_t( i ) - g_t( j ) < 3.0f && ( ghost.retry_j != j || ghost.retries < 3 ))
		{
			ghost.retries = ghost.retry_j == j ? ghost.retries + 1 : 1;
			ghost.retry_j = j;
			for( b = j; b > ghost.start[ghost.tr] && g_t( j ) - g_t( b ) < 1.0f; b-- )
				;
			ghost.back = b;
			ghost.fired = b;
			ghost.best_at = b;
			ghost.best_t = now;
			/* (what is done again on the way is done anew: a leap already made once
			   was not held for its plate the second time, and the user stood
			   on its brink till the clock ran out, c4a1e, K13 PC es. Not where
			   a press, a talk or a fight lies between: those are done once) */
			{
				int again = ghost.passed > b;

				for( int q = b; again && q <= ghost.passed; q++ )
				{
					int m = ghost.f[q].must;

					again = !m || m == 1 || m == 3 || m == 5 || ( m >= 10 && m <= 12 ) || ( m >= 16 && m <= 18 ) || ( m >= 20 && m <= 22 ) || ( m >= 24 && m <= 26 );
				}
				if( again )
					ghost.passed = b;
			}
			Bot_Say( "rp-bot: on %s the runner's jump at his frame %d missed: back to his frame %d, try %d\n", bot.map,
				j - ghost.start[ghost.tr], b - ghost.start[ghost.tr], ghost.retries );
			ghost.back_t = now;
			i = b;
			d2 = 95.0f * 95.0f;
		}
	}
	/* something shut in the way: a pane is broken, a door is waited for, as
	   a player does (the retinal scanner's, the airlock's: opened by a
	   scientist or a guard on the time; handed to the route after 4 s
	   it was 8 of the 21 rescues of the first run on the player's
	   routes, K13 PC); 60 s at one place */
	if( i <= ghost.best_at + 2 && now - ghost.best_t > 0.8 && now - ghost.best_t < 14.0 && !ghost.wait_t && ghost.back < 0
		&& ( me->v.flags & FL_ONGROUND ) && me->v.groundentity && !( me->v.groundentity->v.spawnflags & 1 )
		&& !Q_strcmp( SV_GetString( me->v.groundentity->v.classname ), "func_breakable" )
		&& ghost.f[Ghost_At( i, 0.6f )].org[2] < me->v.origin[2] - 20.0f )
	{
		/* a grate the user stands on and the way goes down through:
		   broken, looking at it (c1a1c's vent, K13 PC) */
		const edict_t *b = me->v.groundentity;
		vec3_t c, d;

		for( int x = 0; x < 3; x++ )
			c[x] = bound( b->v.absmin[x] + 1.0f, me->v.origin[x], b->v.absmax[x] - 1.0f ) - me->v.origin[x] - me->v.view_ofs[x];
		Ghost_Hold( me, b, VectorLength( c ), now );
		VectorAngles( c, d );
		memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
		ghost.cmd.viewangles[0] = bound( -89.0f, -d[0] < -180.0f ? -d[0] + 360.0f : -d[0], 89.0f );
		ghost.cmd.viewangles[1] = d[1];
		ghost.cmd.buttons = IN_ATTACK | ( ghost.f[i].btn & IN_DUCK );
		ghost.on = __LINE__;
		return 1;
	}
	/* (sooner than a way round is looked for, 0.6 s: that took the
	   user off c3a2e's crates between blows till the route had the
	   user, K13 PC) */
	if( i <= ghost.best_at + 2 && now - ghost.best_t > 0.5 && !ghost.wait_t && ghost.back < 0 && !plan.n )
	{
		const ghostf_t *to = &ghost.f[Ghost_At( i, 0.4f )];
		vec3_t  q;
		trace_t tr;
		const char *what;

		VectorSet( q, to->org[0], to->org[1], me->v.origin[2] );
		{
			float dx = q[0] - me->v.origin[0], dy = q[1] - me->v.origin[1], h = sqrtf( dx * dx + dy * dy );

			if( h > 1.0f && h < 96.0f )
			{
				q[0] = me->v.origin[0] + dx / h * 96.0f;
				q[1] = me->v.origin[1] + dy / h * 96.0f;
			}
		}
		if(( to->btn & IN_DUCK ) && !( me->v.flags & FL_DUCKING ))
		{
			/* (as the user is crouched: stood up at a vent's grate, the wall
			   over it was hit first, and the grate never broken, c1a1c,
			   K13 PC) */
			vec3_t a, mi, ma;

			VectorCopy( me->v.origin, a );
			a[2] -= 18.0f;
			q[2] = a[2];
			VectorSet( mi, -16.0f, -16.0f, -18.0f );
			VectorSet( ma, 16.0f, 16.0f, 18.0f );
			tr = SV_Move( a, mi, ma, q, MOVE_NORMAL, me, false );
		}
		else
			tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, q, MOVE_NORMAL, me, false );
		/* (over a step or a sill in the way too: a vent's grate stood
		   behind a step, a window's pane over its sill, and only the
		   step was seen, c1a2's frames 396 and 888, K13 PC) */
		for( int up = 6; up <= 48 && ( !tr.ent || tr.ent == svgame.edicts ); up += 6 )
		{
			vec3_t  a, b, mi, ma;
			trace_t t2;

			VectorSet( mi, -16.0f, -16.0f, -18.0f );
			VectorSet( ma, 16.0f, 16.0f, 18.0f );
			VectorCopy( me->v.origin, a );
			a[2] += (( me->v.flags & FL_DUCKING ) ? 0.0f : -18.0f ) + up;
			VectorCopy( q, b );
			b[2] = a[2];
			t2 = SV_Move( a, mi, ma, b, MOVE_NORMAL, me, false );
			if( t2.startsolid )
				break;
			if( Ghost_Breaks( t2.ent ))
				tr = t2;
		}
		/* (and right where the user is led, near: the look 96 on along the
		   way 0.4 s ahead passed beside c1a4's crate and planks, which
		   held the user 4 s and gave the user to the route, frames 25
		   and 227, K13 PC) */
		for( int near = 0; near < 2 && ( !tr.ent || tr.ent == svgame.edicts ); near++ )
		{
			const ghostf_t *w = near ? &ghost.f[i] : &ghost.f[Ghost_At( i, 0.3f )];
			vec3_t  b;
			trace_t t2;

			VectorSet( b, w->org[0], w->org[1], me->v.origin[2] );
			t2 = SV_Move( me->v.origin, me->v.mins, me->v.maxs, b, MOVE_NORMAL, me, false );
			if( Ghost_Breaks( t2.ent ))
				tr = t2;
		}
		what = tr.ent && tr.ent != svgame.edicts ? SV_GetString( tr.ent->v.classname ) : "";
		if( ghost.shut_i < 0 || abs( i - ghost.shut_i ) > 60 )
		{
			ghost.shut_i = i;
			ghost.shut_t = now;
		}
		/* (15 s for each thing, from the last hit that hurt it: c1a4's
		   doorway has six planks and two crates, and the one 15 s for
		   the place ran out on the third, K13 PC) */
		if( Ghost_Breaks( tr.ent ))
		{
			static const edict_t *shut_e;
			static float shut_hp;

			if( tr.ent != shut_e || tr.ent->v.health < shut_hp )
			{
				if( tr.ent != shut_e )
					Bot_Say( "rp-bot: on %s a %s in the way, health %.0f, top %.0f over his feet: to be broken with %s\n", bot.map, what,
						tr.ent->v.health, tr.ent->v.absmax[2] - me->v.absmin[2], SV_GetString( me->v.weaponmodel ));
				ghost.shut_i = i;
				ghost.shut_t = now;
			}
			else if( now - ghost.shut_t > 3.0 )
			{
				/* (3 s and no harm to it: the gun is empty. The crowbar
				   never is; c2a5x's window, K13 PC wb) */
				static double bar_t;

				if( now - bar_t > 5.0 || bar_t > now )
				{
					bar_t = now;
					Cbuf_AddText( "weapon_crowbar\n" );
				}
			}
			shut_e = tr.ent;
			shut_hp = tr.ent->v.health;
		}
		/* (one shot down in the way, still falling: solid till it lies.
		   Waited for, 6 s at most: the way round it that was looked for
		   ended behind a crate, c2a1a's soldier, K13 PC) */
		if( *what && ( tr.ent->v.flags & FL_MONSTER ) && tr.ent->v.deadflag == DEAD_DYING && now - ghost.shut_t < 6.0 )
		{
			static double fall_t;

			if( fall_t > now || now - fall_t > 6.0 )
				Bot_Say( "rp-bot: on %s waits for a %s to fall\n", bot.map, what );
			fall_t = now;
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
		/* (one that bullets can't hurt is walked round, as every player does:
		   the user shot at c2a1's gargantua, 64 wide in a hall of 360, till
		   the route took the user, K13 PC. Of the headings beside the way
		   to the runner's place 0.9 s on, the least turned that is clear
		   for 72 and has a floor; the side kept while it is clear) */
		if( *what && !Q_strcmp( what, "monster_gargantua" ) && tr.ent->v.deadflag == DEAD_NO && ( me->v.flags & FL_ONGROUND )
			&& now - ghost.shut_t < 15.0 )
		{
			static float side = 1.0f;
			static double said_t;
			const ghostf_t *on = &ghost.f[Ghost_At( i, 0.9f )];
			float base = atan2f( on->org[1] - me->v.origin[1], on->org[0] - me->v.origin[0] );

			for( int k = 1; k <= 14; k++ )
			{
				float   a = base + side * ( k & 1 ? 1.0f : -1.0f ) * (( k + 1 ) / 2 ) * 0.3f;
				vec3_t  p, q;
				trace_t w;

				VectorSet( p, me->v.origin[0] + 72.0f * cosf( a ), me->v.origin[1] + 72.0f * sinf( a ), me->v.origin[2] );
				w = SV_Move( me->v.origin, me->v.mins, me->v.maxs, p, MOVE_NORMAL, me, false );
				if( w.startsolid || w.fraction < 1.0f )
					continue;
				VectorSet( q, p[0], p[1], p[2] - 60.0f );
				w = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NOMONSTERS, me, false );
				if( w.fraction >= 1.0f )
					continue;
				if( !( k & 1 ))
					side = -side;
				if( said_t > now || now - said_t > 5.0 )
					Bot_Say( "rp-bot: on %s a gargantua in the way: walked round, %.0f degrees\n", bot.map, ( a - base ) * 57.3f );
				said_t = now;
				memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
				VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
				Ghost_Steer( me, p[0] - me->v.origin[0], p[1] - me->v.origin[1] );
				ghost.best_t = now;
				ghost.on = __LINE__;
				return 1;
			}
		}
		/* (and a monster that blocks the way, fought as it would be) */
		if(( Ghost_Breaks( tr.ent )
			|| ( *what && ( tr.ent->v.flags & FL_MONSTER ) && tr.ent->v.deadflag == DEAD_NO && !Bot_Friendly( what )))
			&& now - ghost.shut_t < 15.0 )
		{
			vec3_t c, d;

			for( int x = 0; x < 3; x++ )
			{
				/* (a pane's nearest part, not its middle: a crowbar
				   reaches 32) */
				float eye = me->v.origin[x] + me->v.view_ofs[x], in = ( tr.ent->v.absmax[x] - tr.ent->v.absmin[x] ) * 0.5f;

				if( in > 8.0f && !( tr.ent->v.flags & FL_MONSTER ))
					in = 8.0f;
				c[x] = bound( tr.ent->v.absmin[x] + in, eye, tr.ent->v.absmax[x] - in ) - eye;
			}
			/* (the user within its box, a grate set aslant: its nearest part came
			   out as the eye, and the user hit the air for 15 s. Along the
			   way it bars then, from level to the feet by turns; c4a1a's,
			   K13 PC gf) */
			if( Ghost_Breaks( tr.ent ) && fabsf( c[0] ) < 4.0f && fabsf( c[1] ) < 4.0f )
			{
				static const float down[] = { 0.0f, -20.0f, -40.0f, 20.0f };

				c[0] = q[0] - me->v.origin[0];
				c[1] = q[1] - me->v.origin[1];
				VectorScale( c, 32.0f / ( sqrtf( c[0] * c[0] + c[1] * c[1] ) + 0.01f ), c );
				c[2] = down[(int)( now * 1.5 ) & 3];
			}
			Ghost_Hold( me, tr.ent, VectorLength( c ), now );
			VectorAngles( c, d );
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			ghost.cmd.viewangles[0] = -d[0] < -180.0f ? -d[0] + 360.0f : -d[0];
			ghost.cmd.viewangles[1] = d[1];
			/* (never after a monster over an edge: c4a1e's controller, flying
			   beside the high ledge, drew the user off it, K13 PC em) */
			{
				vec3_t  e0, e1;
				trace_t te;
				float   ya = DEG2RAD( d[1] );
				int     floor = !( me->v.flags & FL_ONGROUND ) || me->v.waterlevel >= 2 || !( tr.ent->v.flags & FL_MONSTER );

				for( int s = 1; s <= 2 && !floor; s++ )
				{
					VectorSet( e0, me->v.origin[0] + cosf( ya ) * 20.0f * s, me->v.origin[1] + sinf( ya ) * 20.0f * s, me->v.origin[2] + 2.0f );
					VectorSet( e1, e0[0], e0[1], e0[2] - 60.0f );
					te = SV_Move( e0, me->v.mins, me->v.maxs, e1, MOVE_NOMONSTERS, me, false );
					if( !te.startsolid && te.fraction >= 1.0f )
						break;
					if( s == 2 )
						floor = 1;
				}
				if( floor )
					ghost.cmd.forwardmove = 200.0f;
			}
			ghost_break_t = now;
			ghost.cmd.buttons = IN_ATTACK | (( to->btn | ghost.f[i].btn ) & IN_DUCK );
			/* (a plank by the feet: 34 from the eye standing, the crowbar
			   reaches 32: knelt to) */
			if( !( tr.ent->v.flags & FL_MONSTER ) && tr.ent->v.absmax[2] < me->v.origin[2] + ( ghost.cmd.buttons & IN_DUCK ? 40.0f : 0.0f ))
				ghost.cmd.buttons |= IN_DUCK;
			if( now - ghost.shut_t < 0.05 )
				Bot_Say( "rp-bot: on %s a %s in the way: %s\n", bot.map, what, tr.ent->v.flags & FL_MONSTER ? "fought" : "broken" );
			ghost.on = __LINE__;
			return 1;
		}
		/* (killed and falling, it blocks till it lies: stood for, never
		   given up at: c1a1c's bullsquid, dead in 2 s, handed to the route
		   2 s on, K13 PC) */
		if( *what && ( tr.ent->v.flags & FL_MONSTER ) && tr.ent->v.deadflag != DEAD_NO && now - ghost.shut_t < 20.0 )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( me->v.v_angle, ghost.cmd.viewangles );
			ghost.best_t = now - 0.9;
			plan.next_t = now + 0.3;
			ghost.on = __LINE__;
			return 1;
		}
		/* (and a slow fan's blade come down on the user: it can't turn while
		   the user is under it, so back out, let it by, and through;
		   c3a1a's vent) */
		if(( !Q_strncmp( what, "func_door", 9 ) || !Q_strcmp( what, "func_rotating" )) && now - ghost.shut_t < 60.0 && now - ghost.best_t > 2.0 )
		{
			int b;

			for( b = i; b > ghost.start[ghost.tr] && g_t( i ) - g_t( b ) < 6.0f
				&& Ghost_D2( &ghost.f[b], me->v.origin ) < 72.0f * 72.0f; b-- )
				;
			if( now - ghost.shut_t < 3.0 )
				Bot_Say( "rp-bot: on %s a door shut in the way (%s): waited for\n", bot.map, SV_GetString( tr.ent->v.targetname ));
			/* (back a little: a scientist's place at the scanner is often
			   the user's; then up to it again) */
			ghost.back = b;
			ghost.back_t = now;
			ghost.hold_until = now + 2.0;
			ghost.best_at = b;
			ghost.best_t = now;
			i = b;
			d2 = 95.0f * 95.0f;
		}
	}
	/* the runner's last place, and the user there: what takes them on is not
	   come yet (Xen's portal opens 20 s after its third button). Waited for,
	   90 s at most, as the runner did */
	{
		static double end_t;
		static int    end_i = -1;

		if( i >= ghost.start[ghost.tr] + ghost.len[ghost.tr] - 3 && d2 < 48.0f * 48.0f && ghost.back < 0 && now - ghost.best_t > 3.0 )
		{
			if( end_i != i || end_t > now )
			{
				end_i = i;
				end_t = now;
				Bot_Say( "rp-bot: on %s at the runner's last place: waits for the way on\n", bot.map );
			}
			if( now - end_t < 90.0 )
				ghost.best_t = now - 3.0;
		}
	}
	/* (a named rock only the game's own story breaks, square in the way: the
	   beast's smash takes 4 s and more to come to it, c4a1b. Waited for,
	   40 s at most, not walked away from, K13 PC cz) */
	if( i <= ghost.best_at + 2 && now - ghost.best_t > 4.0 && !ghost.wait_t )
	{
		static const edict_t *rock;
		static double rock_t;
		const ghostf_t *to = &ghost.f[Ghost_At( i, 0.3f )];
		vec3_t  q;
		trace_t tr;

		VectorSet( q, to->org[0], to->org[1], me->v.origin[2] );
		tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, q, MOVE_NORMAL, me, false );
		if( tr.fraction < 1.0f && tr.ent && tr.ent != svgame.edicts && !tr.ent->free && ( tr.ent->v.spawnflags & 1 )
			&& !Q_strcmp( SV_ClassName( tr.ent ), "func_breakable" ) && *SV_GetString( tr.ent->v.targetname ))
		{
			if( rock != tr.ent || rock_t > now )
			{
				rock = tr.ent;
				rock_t = now;
				Bot_Say( "rp-bot: on %s waits for the %s in his way to be broken by the story\n", bot.map, SV_GetString( tr.ent->v.targetname ));
			}
			if( now - rock_t < 40.0 )
				ghost.best_t = now - 3.0;
		}
	}
	if( i <= ghost.best_at + 2 && now - ghost.best_t > 4.0 && !ghost.wait_t )
	{
		if( ghost.said != 2 )
		{
			const ghostf_t *to = &ghost.f[Ghost_At( i, 0.3f )];
			vec3_t  q;
			trace_t tr;

			VectorSet( q, to->org[0], to->org[1], me->v.origin[2] );
			tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, q, MOVE_NORMAL, me, false );
			Bot_Say( "rp-bot: on %s no way along the runner's track for 4 s (his frame %d): the route has him; the way %.2f clear%s%s, plane %.2f %.2f %.2f\n", bot.map,
				i - ghost.start[ghost.tr], tr.fraction, tr.ent && tr.ent != svgame.edicts ? ", hit " : "",
				tr.ent && tr.ent != svgame.edicts ? SV_GetString( tr.ent->v.classname ) : "", tr.plane.normal[0], tr.plane.normal[1], tr.plane.normal[2] );
		}
		if( ghost.said != 2 )
		{
			/* (who is still about, for a door that waits on them) */
			int said = 0;

			for( int k = svgame.globals->maxClients + 1; k < svgame.numEntities && said < 8; k++ )
			{
				edict_t *e = &svgame.edicts[k];
				vec3_t   dv;

				if( e->free || !( e->v.flags & FL_MONSTER ))
					continue;
				VectorSubtract( e->v.origin, me->v.origin, dv );
				if( VectorLength( dv ) > 1200.0f )
					continue;
				said++;
				Bot_Say( "rp-bot: about: %s %s at (%.0f %.0f %.0f), health %.0f, dead %d\n", SV_ClassName( e ), SV_GetString( e->v.targetname ),
					e->v.origin[0], e->v.origin[1], e->v.origin[2], e->v.health, e->v.deadflag );
			}
		}
		ghost.said = 2;
		/* (given up again within 2 s of the runner's play of the last:
		   the route kept longer each time, 4, 12, 36 s, so its own stall
		   clock reaches its rescue: c1a0e's ladder, 400 s with none, K13
		   PC) */
		ghost.gives = ( ghost.gave_at >= 0 && abs( i - ghost.gave_at ) < 500 ) ? ghost.gives + 1 : 0;
		ghost.off_until = now + 4.0 * ( ghost.gives >= 2 ? 9.0 : ghost.gives == 1 ? 3.0 : 1.0 );
		ghost.best_t = now;
		ghost.gave_at = i;
		if( ghost.gives && ghost.passed < i + 1 )
			ghost.passed = Ghost_Lim( me->v.origin, i ) <= i + 30 ? Ghost_Lim( me->v.origin, i ) : i;
		return 0;
	}
	if( i > ghost.best_at + 2 )
	{
		ghost.best_at = i;
		ghost.best_t = now;
		ghost.said = 0;
	}
	if( i < ghost.at && ghost.fired > i )
		ghost.fired = i; // gone back: presses ahead given again when reached
	ghost.at = i;
	end = ghost.start[ghost.tr] + ghost.len[ghost.tr] - 1;
	/* (and c1a1c's elevator: its doors shut, then the level changes) */
	if( i >= end - 2 && ( !Q_stricmp( bot.map, "c1a0e" ) || ( !Q_stricmp( bot.map, "c1a1c" ) && !Q_stricmp( bot.to, "c1a2" ))))
	{
		ghost.done_t = now;
		Bot_Say( "rp-bot: on %s the runner's track is done: the game changes the level itself, waited for\n", bot.map );
	}
	/* carried past a mine's beam that the runner had yet to jump: on from
	   the first of the places beyond it, never back through it (c2a5d's
	   second step: drawn back 20, the map lost, K13 PC) */
	Plan_Beams( me );
	if( plan_beams && ( me->v.flags & FL_ONGROUND ) && !plan.n )
	{
		float  h = ( me->v.flags & FL_DUCKING ) ? 18.0f : 36.0f;
		int    q;
		vec3_t a;

		for( q = i; q < end && g_t( q ) - g_t( i ) < 2.0f; q = Q_max( q + 1, Ghost_At( q, 0.05f )))
		{
			int hit = 0;

			for( int s = 1; s <= 4 && !hit; s++ )
			{
				a[0] = me->v.origin[0] + ( ghost.f[q].org[0] - me->v.origin[0] ) * s * 0.25f;
				a[1] = me->v.origin[1] + ( ghost.f[q].org[1] - me->v.origin[1] ) * s * 0.25f;
				a[2] = me->v.origin[2];
				hit = Plan_InBeam( a, h, h );
			}
			if( !hit )
				break;
		}
		if( q > i && q < end && g_t( q ) - g_t( i ) < 2.0f && !Plan_InBeam( me->v.origin, h - 4.0f, h - 4.0f )
			&& Ghost_D2( &ghost.f[q], me->v.origin ) < 90.0f * 90.0f )
		{
			i = q;
			ghost.at = i;
			ghost.fired = Q_max( ghost.fired, i );
		}
	}
	if( bot_fine > 0 )
	{
		/* a mine gone or its trap set off: which, and where the user
		   was; and each breakable that broke near a mine (c2a5d's
		   shelves) */
		static struct { vec3_t at; int e, seen; float hp; } mine[64];
		static int    mines;
		static string mof;

		if( Q_strcmp( mof, bot.map ))
			mines = 0;
		Q_strncpy( mof, bot.map, sizeof( mof ));
		for( int m = 0; m < mines; m++ )
			mine[m].seen = 0;
		for( int j = 1 + svs.maxclients; j < svgame.numEntities; j++ )
		{
			edict_t *e = &svgame.edicts[j];
			int      m, br;
			vec3_t   c;

			if( e->free || !e->v.classname )
				continue;
			br = !Q_strcmp( SV_ClassName( e ), "func_breakable" );
			if(( !br && Q_strcmp( SV_ClassName( e ), "monster_tripmine" )) || ( br && Q_strcmp( SV_GetString( e->v.target ), "leveldead_mm" )))
				continue;
			VectorAverage( e->v.absmin, e->v.absmax, c );
			for( m = 0; m < mines && mine[m].e != j; m++ );
			if( m == mines && mines < 64 )
			{
				mines++;
				mine[m].e = j;
				mine[m].hp = e->v.health;
				Bot_Say( "rp-bot: on %s %s %d at (%.0f %.0f %.0f) angles %.0f %.0f %.0f health %.0f\n", bot.map, SV_ClassName( e ), j, c[0], c[1], c[2],
					e->v.angles[0], e->v.angles[1], e->v.angles[2], e->v.health );
			}
			if( m < mines )
			{
				if( e->v.health < mine[m].hp )
					Bot_Say( "rp-bot: on %s %s %d at (%.0f %.0f %.0f) hit: health %.0f to %.0f, he at (%.0f %.0f %.0f), keys %x\n", bot.map, SV_ClassName( e ), j, c[0], c[1], c[2],
						mine[m].hp, e->v.health, me->v.origin[0], me->v.origin[1], me->v.origin[2], me->v.button );
				mine[m].hp = e->v.health;
				VectorCopy( c, mine[m].at );
				mine[m].seen = 1;
			}
		}
		for( int m = 0; m < mines; m++ )
			if( !mine[m].seen && mine[m].hp > -9999.0f )
			{
				mine[m].hp = -9999.0f;
				Bot_Say( "rp-bot: on %s the thing %d at (%.0f %.0f %.0f) is gone, he at (%.0f %.0f %.0f), keys %x\n", bot.map, mine[m].e, mine[m].at[0], mine[m].at[1], mine[m].at[2],
					me->v.origin[0], me->v.origin[1], me->v.origin[2], me->v.button );
			}
	}
	if( bot_fine > 0 )
	{
		/* one of the side hurt: by what, said (c3a2 loads its save when
		   the scanner's scientist is) */
		static float  h[2048];
		static string of;

		if( Q_strcmp( of, bot.map ))
			memset( h, 0, sizeof( h ));
		Q_strncpy( of, bot.map, sizeof( of ));
		for( int j = 1 + svs.maxclients; j < Q_min( svgame.numEntities, 2048 ); j++ )
		{
			edict_t *e = &svgame.edicts[j];

			if( e->free || !e->v.classname || ( Q_strcmp( SV_ClassName( e ), "monster_scientist" ) && Q_strcmp( SV_ClassName( e ), "monster_barney" )))
				continue;
			if( e->v.health < h[j] )
				Bot_Say( "rp-bot: on %s %s %d hurt: %.0f to %.0f, at (%.0f %.0f %.0f), by %s, his keys %x, with %s\n", bot.map, SV_ClassName( e ), j, h[j], e->v.health,
					e->v.origin[0], e->v.origin[1], e->v.origin[2], e->v.dmg_inflictor && !e->v.dmg_inflictor->free ? SV_ClassName( e->v.dmg_inflictor ) : "none",
					me->v.button, SV_GetString( me->v.weaponmodel ));
			h[j] = e->v.health;
		}
	}
	g = &ghost.f[i];
	k = Ghost_At( i, 0.15f );
	{
		/* (never led past a button or a room still to do: c1a1b's first
		   frame is its button, and the place 0.15 s on drew the user
		   25 off it, 4 s stood there, K13 PC) */
		int far = Ghost_Lim( me->v.origin, i );

		if( k > far )
			k = far > i ? far : i;
	}
	tg = &ghost.f[k];

	{
		static double tt;
		if( bot_fine > 0 && ( now - tt >= 0.1 || now < tt ))
		{
			tt = now;
			Bot_Say( "rp-bot: ghost %s me %.0f %.0f %.0f v %.0f %.0f %.0f %s%s%s | f %d off %.0f at %.0f %.0f %.0f v %.0f %.0f %.0f %s b %x | to %.0f %.0f %.0f\n",
				bot.map, me->v.origin[0], me->v.origin[1], me->v.origin[2], me->v.velocity[0], me->v.velocity[1], me->v.velocity[2],
				( me->v.flags & FL_ONGROUND ) ? "ground" : "air", ( me->v.flags & FL_DUCKING ) ? " ducked" : "",
				me->v.movetype == MOVETYPE_FLY ? " ladder" : "", i - ghost.start[ghost.tr], sqrtf( d2 ), g->org[0], g->org[1], g->org[2],
				g->vel[0], g->vel[1], g->vel[2], g->ground ? "ground" : "air", g->btn, tg->org[0], tg->org[1], tg->org[2] );
		}
	}
	/* the floor the runner is about to stand on, gone (a lift not down
	   yet): wait at the edge, braking, 30 s at most */
	/* (never a lift's own far end: waited for beside c1a1c's lift 30 s,
	   the user saw it leave without the user) */
	int fl = Ghost_At( i, 0.4f );

	for( int q = i + 1; q <= fl; q++ )
		/* (nor a crate's far end, over the edge it is pushed off: waited
		   for 30 s and then run at crooked, c2a3b's, K13 PC dv) */
		if( ghost.f[q].must == 3 || ghost.f[q].must == 5 || ghost.f[q].must == 12 || ghost.f[q].must == 23 )
			fl = q - 1;
	/* (carried by a moving floor himself: the way ahead comes with it,
	   c2a3's train stood braking on 30 s, past where the runner leaves it) */
	if( !Ghost_Floor( me, &ghost.f[fl] ) && ( me->v.flags & FL_ONGROUND )
		&& !( me->v.groundentity && VectorLength( me->v.groundentity->v.velocity ) > 40.0f ))
	{
		if( !ghost.wait_t )
		{
			ghost.wait_t = now;
			Bot_Say( "rp-bot: on %s the floor the runner stood on isn't there yet: waiting\n", bot.map );
		}
		if( now - ghost.wait_t < 30.0 )
		{
			memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
			VectorCopy( g->ang, ghost.cmd.viewangles );
			{
				float vx = me->v.velocity[0], vy = me->v.velocity[1];
				yaw = DEG2RAD( g->ang[1] );
				ghost.cmd.forwardmove = -( vx * cosf( yaw ) + vy * sinf( yaw ));
				ghost.cmd.sidemove = -( vx * sinf( yaw ) - vy * cosf( yaw ));
			}
			ghost.best_t = now;
			ghost.on = __LINE__;
			return 1;
		}
	}
	else
		ghost.wait_t = 0.0;

	/* the move: the runner's own speed a moment on (feed-forward), and the
	   gap to the runner's place pulled shut, 5 of it a second
	   (feedback): a moving path followed as a tracking controller does.
	   Aimed only at the place 0.15 s ahead, a crouched runner's 50 a
	   second was a gap of 8 units, a creep the floor's friction stopped:
	   the user stood at c1a4k's frame 392 (K13 PC) */
	{
		const ghostf_t *ff = &ghost.f[Ghost_At( i, 0.05f )];

		wish[0] = ff->vel[0] + 5.0f * ( g->org[0] - me->v.origin[0] );
		wish[1] = ff->vel[1] + 5.0f * ( g->org[1] - me->v.origin[1] );
		wish[2] = 0.0f;
		/* slower than the floor's friction lets a key move the user (under
		   ~100 a second, HL's stopspeed): toward the runner's place 0.15
		   s on at 150 while there is a gap to it. The runner eased up to
		   a button at 30 a second; given 30, Gordon stood (c1a0b's frame
		   1,739, K13 PC) */
		{
			float dx = tg->org[0] - me->v.origin[0], dy = tg->org[1] - me->v.origin[1];
			float gap = sqrtf( dx * dx + dy * dy ), w = sqrtf( wish[0] * wish[0] + wish[1] * wish[1] );

			if( w < 150.0f && gap > 4.0f )
			{
				wish[0] = dx / gap * 150.0f;
				wish[1] = dy / gap * 150.0f;
			}
		}
	}
	/* (crouched, HL gives a third of the speed the keys ask for: asked for
	   in full, or the user creeps at 50 and a slope's friction stops
	   the user, c1a2's sloped vent at frame 1020, K13 PC) */
	if(( me->v.flags & FL_DUCKING ) && ( me->v.flags & FL_ONGROUND ))
	{
		wish[0] *= 3.0f;
		wish[1] *= 3.0f;
	}
	/* a corner between the user and the runner's place 0.15 s on (the user
	   is off to one side of the runner's line, on the wall's side):
	   the farthest of the runner's places up to it the user has a
	   clear line to, at the runner's speed, a pure pursuit kept to
	   what the user can reach (c1a0a's frame 5,935, pinned 28 off the
	   line on a door's frame, K13 PC) */
	if( me->v.flags & FL_ONGROUND )
	{
		vec3_t a, b;
		int    aim = -1;

		for( int j = k; j >= i; j = j - 1 - ( j - i ) / 8 )
		{
			trace_t tr;

			VectorCopy( me->v.origin, a );
			a[2] += 18.0f; // a step the user can climb
			VectorSet( b, ghost.f[j].org[0], ghost.f[j].org[1], a[2] );
			tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
			if( !tr.startsolid && tr.fraction >= 1.0f )
			{
				aim = j;
				break;
			}
		}
		if( aim != k )
		{
			const ghostf_t *ag = &ghost.f[aim >= 0 ? aim : i];
			float dx = ag->org[0] - me->v.origin[0], dy = ag->org[1] - me->v.origin[1];
			float gap = sqrtf( dx * dx + dy * dy ), sp = sqrtf( ag->vel[0] * ag->vel[0] + ag->vel[1] * ag->vel[1] );

			if( sp < 150.0f )
				sp = 150.0f;
			if( gap > 1.0f )
			{
				wish[0] = dx / gap * sp;
				wish[1] = dy / gap * sp;
			}
		}
	}
	/* stopped on the floor though moving on (a scientist, a guard, a barrel
	   where the runner's way was clear): round it, as a player steps
	   round, to a place 48 off, at 45 then 90 degrees each side, that
	   the user reaches in a clear line and from which the runner's place
	   0.15 s on is clear too, for 0.6 s (c1a0e's frame 1,131: a
	   scientist, test_airlock_sci2, where the runner had walked, K13 PC) */
	{
		static double slow_t, round_until;
		static vec3_t round_to;
		float sp2 = me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1];
		float w2 = wish[0] * wish[0] + wish[1] * wish[1];

		/* (the clock starts again each map: a turn begun on the last map
		   held for as long as that map had run, and the user walked at
		   its place, not this one's: c1a0d, c1a1a, c1a1c, c1a1f, c1a1d,
		   100 to 280 off each, K13 PC) */
		if( round_until > now + 0.6 )
			round_until = 0.0;
		if( slow_t > now )
			slow_t = 0.0;
		if( now < round_until )
		{
			float dx = round_to[0] - me->v.origin[0], dy = round_to[1] - me->v.origin[1], gp = sqrtf( dx * dx + dy * dy );

			if( gp > 6.0f )
			{
				wish[0] = dx / gp * 250.0f;
				wish[1] = dy / gp * 250.0f;
			}
			else
				round_until = 0.0;
		}
		else if(( me->v.flags & FL_ONGROUND ) && sp2 < 20.0f * 20.0f && w2 > 100.0f * 100.0f )
		{
			if( !slow_t )
				slow_t = now;
			if( now - slow_t > 0.5 )
			{
				float base = atan2f( wish[1], wish[0] );
				static const float turns[4] = { 0.785f, -0.785f, 1.571f, -1.571f };

				slow_t = 0.0;
				{
					static double named_t;
					static const edict_t *named_e;
					vec3_t        to;

					VectorSet( to, me->v.origin[0] + 24.0f * cosf( base ), me->v.origin[1] + 24.0f * sinf( base ), me->v.origin[2] );
					trace_t w = SV_Move( me->v.origin, me->v.mins, me->v.maxs, to, MOVE_NORMAL, me, false );

					if( named_t > now || now - named_t > 3.0 || w.ent != named_e )
					{
						named_t = now;
						named_e = w.ent;
						Bot_Say( "rp-bot: on %s held at his frame %d by %s %s, %.2f of 24 clear, %.0f health, dead %d\n", bot.map, i - ghost.start[ghost.tr],
							w.ent ? SV_ClassName( w.ent ) : "nothing", w.ent ? SV_GetString( w.ent->v.targetname ) : "", w.fraction,
							w.ent ? w.ent->v.health : 0.0f, w.ent ? (int)w.ent->v.deadflag : 0 );
					}
				}
				for( int t = 0; t < 4; t++ )
				{
					vec3_t  p, q;
					trace_t a, b;

					VectorSet( p, me->v.origin[0] + 48.0f * cosf( base + turns[t] ), me->v.origin[1] + 48.0f * sinf( base + turns[t] ), me->v.origin[2] );
					a = SV_Move( me->v.origin, me->v.mins, me->v.maxs, p, MOVE_NORMAL, me, false );
					if( a.startsolid || a.fraction < 1.0f )
						continue;
					VectorSet( q, tg->org[0], tg->org[1], p[2] );
					b = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NORMAL, me, false );
					if( b.startsolid || b.fraction < 0.9f )
						continue;
					/* (with floor there: stepped aside off c2a5f's pipe, 60
					   wide, the user fell to the yard, K13 PC) */
					VectorSet( q, p[0], p[1], p[2] - 60.0f );
					b = SV_Move( p, me->v.mins, me->v.maxs, q, MOVE_NOMONSTERS, me, false );
					if( b.fraction >= 1.0f )
						continue;
					VectorCopy( p, round_to );
					round_until = now + 0.6;
					Bot_Say( "rp-bot: on %s something in the runner's way: round it, %.0f degrees\n", bot.map, turns[t] * 57.3f );
					break;
				}
			}
		}
		else
			slow_t = 0.0;
	}
	/* a floor the track walks on that is not there now: a lift still away,
	   its door open. Waited for at the edge, 40 s at a place, as a player
	   looks before the user steps in (c1a0c's lift, fallen past and put
	   on, K13 PC) */
	if(( me->v.flags & FL_ONGROUND ) && g->ground )
	{
		static double void_t;
		static int    void_i = -1;
		int  n = Ghost_At( i, 0.25f ), up = 1;
		int  far = Ghost_At( i, 0.8f );

		for( int j = i; j <= far && up; j++ )
			up = ghost.f[j].ground && !( ghost.f[j].btn & IN_JUMP ) && fabsf( ghost.f[j].org[2] - me->v.origin[2] ) < 40.0f;
		if( up )
		{
			vec3_t  a, b;
			trace_t tr;

			VectorSet( a, ghost.f[n].org[0], ghost.f[n].org[1], me->v.origin[2] + 2.0f );
			tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, a, MOVE_NOMONSTERS, me, false );
			if( !tr.startsolid && tr.fraction >= 1.0f )
			{
				VectorCopy( a, b );
				b[2] -= 120.0f;
				tr = SV_Move( a, me->v.mins, me->v.maxs, b, MOVE_NOMONSTERS, me, false );
				if( !tr.startsolid && tr.fraction >= 1.0f )
				{
					if( void_i < 0 || abs( i - void_i ) > 40 || void_t > now )
					{
						void_i = i;
						void_t = now;
						Bot_Say( "rp-bot: on %s no floor yet where the way goes on (his frame %d): waited for\n", bot.map, i - ghost.start[ghost.tr] );
					}
					if( now - void_t < 40.0 )
					{
						/* stopped where the user stands */
						wish[0] = wish[1] = 0.0f;
						ghost.best_t = now;
					}
				}
			}
		}
	}
	/* in the air: HL adds speed only along the key's direction, and only up
	   to 30 of it (PM_AirAccelerate), so a key pointed where the user
	   should go, nearly the way the user already flies, adds nothing. The
	   key pointed along the change of speed wanted, as an air-strafing
	   player and bxt's strafe planner do (c1a0's jump into the vent,
	   frame 4,953: 11 off at the take-off, 45 off at the ledge, K13 PC) */
	/* a ladder leapt at: pressed into till it is caught, never braked at
	   its face (c1a2b's shaft: 280 a second to 125 the last 20 units, and
	   down past its foot, K13 PC) */
	if( !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2 && me->v.movetype != MOVETYPE_FLY )
	{
		for( int j = 1; j < svgame.numEntities; j++ )
		{
			edict_t *b = &svgame.edicts[j];
			float cx, cy, gp, bs, al;

			if( b->free || b->v.skin != CONTENTS_LADDER || me->v.origin[2] - 36.0f > b->v.absmax[2] || me->v.origin[2] + 36.0f < b->v.absmin[2] )
				continue;
			cx = bound( b->v.absmin[0], me->v.origin[0], b->v.absmax[0] ) - me->v.origin[0];
			cy = bound( b->v.absmin[1], me->v.origin[1], b->v.absmax[1] ) - me->v.origin[1];
			gp = sqrtf( cx * cx + cy * cy );
			bs = sqrtf( wish[0] * wish[0] + wish[1] * wish[1] );
			if( gp < 1.0f || gp > 90.0f )
				continue;
			/* one the track climbs in the next second, that the user flies at */
			al = ( me->v.velocity[0] * cx + me->v.velocity[1] * cy ) / gp;
			for( k = i; k < end && ghost.f[k].t - g->t < 1.0f; k++ )
				if( !ghost.f[k].ground && fabsf( ghost.f[k].org[0] - bound( b->v.absmin[0], ghost.f[k].org[0], b->v.absmax[0] )) < 18.0f
					&& fabsf( ghost.f[k].org[1] - bound( b->v.absmin[1], ghost.f[k].org[1], b->v.absmax[1] )) < 18.0f )
					break;
			if( k >= end || ghost.f[k].t - g->t >= 1.0f || al < 30.0f )
				continue;
			bs = Q_max( bs, Q_max( al, 200.0f ));
			wish[0] = cx / gp * bs;
			wish[1] = cy / gp * bs;
			break;
		}
	}
	if( !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2 && me->v.movetype != MOVETYPE_FLY )
	{
		float dx = wish[0] - me->v.velocity[0], dy = wish[1] - me->v.velocity[1];
		float dv = sqrtf( dx * dx + dy * dy );

		float vs = sqrtf( me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] );

		/* as hard as the change needs and no harder: a frame of a key at
		   full adds 10 x 320 x its time, ~45, so 5 too fast was braked
		   to 40 too slow (c1a1d's drop onto a ledge at frame 420: 200 a
		   second to 100, and past its edge, K13 PC) */
		float ft = bound( 0.004f, (float)host.frametime, 0.05f ), full = 10.0f * ft * (( me->v.flags & FL_DUCKING ) ? 0.333f : 1.0f );

		if( dv > 2.0f )
		{
			float push = Q_min( dv / full, 320.0f );

			wish[0] = dx / dv * push;
			wish[1] = dy / dv * push;
		}
		/* more speed wanted along the flight too: HL gives none of it, and
		   with it in the key's direction none across either (over 30
		   along it already): the key square across the flight, as a
		   player strafes. c1a2b's jump to the shaft's ladder: 25 off to
		   the side all the way, past it, K13 PC np13 */
		if( vs > 60.0f && ( dx * me->v.velocity[0] + dy * me->v.velocity[1] ) > 0.0f )
		{
			float nx = -me->v.velocity[1] / vs, ny = me->v.velocity[0] / vs, lat = dx * nx + dy * ny;
			float k = bound( -320.0f, lat / full, 320.0f );

			wish[0] = nx * k;
			wish[1] = ny * k;
		}
	}
	yaw = DEG2RAD( g->ang[1] );
	fx = cosf( yaw );
	fy = sinf( yaw );
	memset( &ghost.cmd, 0, sizeof( ghost.cmd ));
	VectorCopy( g->ang, ghost.cmd.viewangles );
	ghost.cmd.forwardmove = bound( -400.0f, wish[0] * fx + wish[1] * fy, 400.0f );
	ghost.cmd.sidemove = bound( -400.0f, wish[0] * fy - wish[1] * fx, 400.0f );
	/* the runner's buttons: held ones as at the frame; a press (jump,
	   use) given once, on the look that reaches the frame the user
	   made it, if not long past (a look that jumped ahead) */
	/* (the move keys too: HL's ladder moves by them, never by the
	   forward and side values, PM_LadderMove; without them Gordon hung
	   on every ladder the runner climbed, c1a1's lift shaft, c1a1d,
	   c1a2a, c1a2b, K13 PC) */
	ghost.cmd.buttons = g->btn & ( IN_DUCK | IN_ATTACK | IN_ATTACK2 | IN_RELOAD | IN_FORWARD | IN_BACK | IN_MOVELEFT | IN_MOVERIGHT );
	/* (a shot of the runner's never fired with one of the side before the
	   gun: with a shotgun in hand it killed c3a2's scientist, whose eye
	   opens the scanner's door, and the game was over, K13 PC) */
	if( ghost.cmd.buttons & ( IN_ATTACK | IN_ATTACK2 ))
		for( int j = 1 + svs.maxclients; j < svgame.numEntities; j++ )
		{
			edict_t *e = &svgame.edicts[j];
			vec3_t  f, d;
			float   l;

			if( e->free || !e->v.classname || e->v.health <= 0.0f || ( Q_strcmp( SV_ClassName( e ), "monster_scientist" )
				&& Q_strcmp( SV_ClassName( e ), "monster_sitting_scientist" ) && Q_strcmp( SV_ClassName( e ), "monster_barney" )))
				continue;
			VectorSubtract( e->v.origin, me->v.origin, d );
			AngleVectors( ghost.cmd.viewangles, f, NULL, NULL );
			l = sqrtf( d[0] * d[0] + d[1] * d[1] );
			if( l < 600.0f && fabsf( d[2] ) < 200.0f && ( l < 40.0f || ( d[0] * f[0] + d[1] * f[1] ) / l > 0.85f ))
			{
				ghost.cmd.buttons &= ~( IN_ATTACK | IN_ATTACK2 );
				break;
			}
		}
	/* (presses ahead of the user: a jump from standing still is made
	   before the user can pass its place; given only once passed,
	   c1a4k's duck-jump onto the pipes waited forever, K13 PC) */
	/* (by place, not time: the frames ahead the runner made within 8 of
	   where Gordon is; 0.1 s ahead at a run was 32 units early, c1a0's
	   jump at frame 4,960 made 20 short, K13 PC) */
	k = i;
	while( k < end && ghost.f[k + 1].t - g->t < 0.5f && Ghost_D2( &ghost.f[k + 1], me->v.origin ) < 8.0f * 8.0f )
		k++;
	/* (none in a map's first 0.7 s: the tape blanks the moves while a load
	   settles, and c1a1b's first press, on its airlock's button, was lost) */
	if( now - ghost.load_t < 0.7 )
		k = ghost.fired;
	for( int j = ghost.fired + 1; j <= k; j++ )
	{
		int was;

		if( j < ghost.start[ghost.tr] || ( g->t - ghost.f[j].t > 0.3f && !( g->t - ghost.f[j].t < 3.0f && Ghost_D2( &ghost.f[j], me->v.origin ) < 8.0f * 8.0f )))
			continue;
		/* (a key down in the track's first frame is a press: the runner
		   came into c1a1b with use held on the airlock's button, and
		   Gordon met the door shut, K13 PC) */
		was = j > ghost.start[ghost.tr] ? ghost.f[j - 1].btn : 0;
		if(( ghost.f[j].btn & IN_JUMP ) && !( was & IN_JUMP ))
		{
			static int hops, kept;

			if( Plan_HopNeedless( me, j ))
				hops++;
			else
			{
				kept++;
				ghost.cmd.buttons |= IN_JUMP;
			}
			if( !(( hops + kept ) % 25 ))
				Bot_Say( "rp-bot: the runner's jumps so far: %d run instead, %d jumped\n", hops, kept );
		}
		if(( ghost.f[j].btn & IN_USE ) && !( was & IN_USE ))
		{
			ghost.cmd.buttons |= IN_USE;
			ghost_used_t = now;
		}
	}
	if( k > ghost.fired )
		ghost.fired = k;
	if( ghost_use )
	{
		ghost.cmd.buttons |= IN_USE;
		ghost_use = 0;
	}
	/* slowed before a way too low to stand in that a crouch fits: crouched
	   under it for a second, renewed while it lasts. The runner's height is
	   the middle's, and c2a3a's beam the user went under in the air, K13 PC
	   ff */
	{
		static double low_until;
		const ghostf_t *up = &ghost.f[Ghost_At( i, 0.15f )];
		float dx = up->org[0] - me->v.origin[0], dy = up->org[1] - me->v.origin[1], d = sqrtf( dx * dx + dy * dy );

		if( low_until > now + 1.0 )
			low_until = 0.0;
		if(( me->v.flags & FL_ONGROUND ) && !( me->v.flags & FL_DUCKING ) && d > 8.0f
			&& me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] < 120.0f * 120.0f )
		{
			vec3_t fwd = { dx / d, dy / d, 0.0f };

			if( Bot_Clear( me, me->v.origin, 0.0f, fwd, 0.0f, 24.0f ) < 100 && Bot_ClearDucked( me, fwd, 0.0f, 24.0f ) >= 100 )
			{
				if( now >= low_until )
					Bot_Say( "rp-bot: on %s a low way at his frame %d: crouched\n", bot.map, i - ghost.start[ghost.tr] );
				low_until = now + 1.0;
			}
		}
		if( now < low_until )
			ghost.cmd.buttons |= IN_DUCK;
	}
	/* stopped on the floor below where the runner stood a moment on (a
	   crate, a ledge the user crouch-jumped onto that Gordon's jump
	   missed): a crouch-jump, as a player does, after 0.3 s held
	   (c1a0's and c1a0b's frame 966, K13 PC) */
	{
		static double low_t, low_at;

		/* (0.3 s on end: begun before a wait and found again after it, it
		   had the user hop where the user stood, and go into c3a2f's
		   ring at 30 a second for want of a run, K13 PC wd) */
		if( low_t > now || low_at > now || now - low_at > 0.15 )
			low_t = 0.0;
		low_at = now;
		const ghostf_t *up = &ghost.f[Ghost_At( i, 0.5f )];
		float upf = up->org[2] + ( up->vz < 20.0f ? -18.0f : -36.0f ), myf = me->v.origin[2] + me->v.mins[2];
		float sp2 = me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1];

		/* (higher, the runner in the air there: a ladder the user went
		   up from here, caught with a jump: c1a0e's frame 5,220,
		   K13 PC) */
		if(( me->v.flags & FL_ONGROUND ) && sp2 < 30.0f * 30.0f && upf - myf > 19.0f && ( upf - myf < 64.0f || !up->ground ))
		{
			if( !low_t )
				low_t = now;
			if( now - low_t > 0.3 )
			{
				ghost.cmd.buttons |= IN_JUMP | IN_DUCK;
				low_t = 0.0;
				Bot_Say( "rp-bot: on %s the runner climbed %.0f here: a crouch-jump\n", bot.map, upf - myf );
			}
		}
		else if( !( me->v.flags & FL_ONGROUND ))
			ghost.cmd.buttons |= g->btn & IN_DUCK ? 0 : ( up->vz < 20.0f ? IN_DUCK : 0 ); // tuck in the air for the ledge
		else
			low_t = 0.0;
	}
	/* on a ladder: the climb steered, never only the runner's keys (the
	   play sampled at 20 a second there in places, c1a0e's shaft, frame
	   5,164: presses between samples lost, Gordon hung at its top, K13
	   PC): forward, looking up or down to the runner's height 0.3 s on,
	   as HL's ladder moves the player along the view */
	if( me->v.movetype == MOVETYPE_FLY )
	{
		int lk = Ghost_At( i, 0.3f );

		/* (never past the place the user jumps off it at: aimed at the floor
		   the user goes to next the user climbed back down, up and down
		   30 short of it. c3a2c's long ladder, K13 PC) */
		for( int k = i; k < lk; k++ )
			if( ghost.f[k].must == 12 && k > ghost.passed )
				lk = k;
		const ghostf_t *lz = &ghost.f[lk];
		float dz = ( lz->org[2] + ( lz->vz < 20.0f ? -18.0f : -36.0f )) - ( me->v.origin[2] + me->v.mins[2] );

		float gx = g->org[0] - me->v.origin[0], gy = g->org[1] - me->v.origin[1];
		int   keys = g->btn & ( IN_FORWARD | IN_BACK | IN_MOVELEFT | IN_MOVERIGHT );

		/* on the runner's line with the keys down: the keys and look, pitch
		   too, as the user climbed: the ladder boost (back and a side key
		   looking down, 400 a second, PM_LadderMove's sum) flies the user
		   off the top of c1a0e's shaft onto a floor 100 above its end,
		   that a climb at 200 never reaches (frame 5,212, K13 PC) */
		if( keys && gx * gx + gy * gy < 16.0f * 16.0f )
		{
			ghost.cmd.buttons = ( ghost.cmd.buttons & ~( IN_FORWARD | IN_BACK | IN_MOVELEFT | IN_MOVERIGHT )) | keys;
			VectorCopy( g->ang, ghost.cmd.viewangles );
		}
		else if( fabsf( dz ) > 4.0f )
		{
			/* looking at the runner's place 0.3 s on: HL's ladder keeps a
			   move along its face and turns a move into it into a
			   climb, so a look at where the user goes closes the gap
			   across the face too (c1a0e's shaft: straight up left
			   the user 40 to the side of the runner's hatch, hung
			   below it, K13 PC) */
			float hx = lz->org[0] - me->v.origin[0], hy = lz->org[1] - me->v.origin[1], h = sqrtf( hx * hx + hy * hy );
			float pitch = -RAD2DEG( atan2f( dz, h > 1.0f ? h : 1.0f ));

			ghost.cmd.buttons = ( ghost.cmd.buttons & ~( IN_BACK | IN_MOVELEFT | IN_MOVERIGHT )) | IN_FORWARD;
			if( h > 8.0f )
				ghost.cmd.viewangles[1] = RAD2DEG( atan2f( hy, hx ));
			ghost.cmd.viewangles[0] = bound( -85.0f, pitch, 85.0f );
		}
	}
	/* in water or on a ladder the runner's pitch and keys climb: up as
	   the user went up */
	if( me->v.waterlevel >= 2 || me->v.movetype == MOVETYPE_FLY )
		ghost.cmd.upmove = bound( -400.0f, ( tg->org[2] - me->v.origin[2] ) * 6.0f, 400.0f );
	ghost.on = __LINE__;
	return 1;
}

/* CL_CreateCmd (tape_rp.c's RP_TapeMove, before the tape takes the move):
   the runner's move, when it steers the user */
void RP_GhostMove( usercmd_t *cmd )
{
	ghost_msec = cmd->msec ? cmd->msec : 31;
	if( !ghost.on )
		return;
	VectorCopy( ghost.cmd.viewangles, cmd->viewangles );
	VectorCopy( ghost.cmd.viewangles, cl.viewangles );
	cmd->forwardmove = ghost.cmd.forwardmove;
	cmd->sidemove = ghost.cmd.sidemove;
	cmd->upmove = ghost.cmd.upmove;
	if( ghost.cmd.impulse )
		cmd->impulse = ghost.cmd.impulse;
	cmd->buttons = ( cmd->buttons & ~( IN_JUMP | IN_DUCK | IN_USE | IN_ATTACK | IN_ATTACK2 | IN_RELOAD | IN_FORWARD | IN_BACK
		| IN_MOVELEFT | IN_MOVERIGHT )) | ghost.cmd.buttons;
	ghost.cmd.buttons &= ~( IN_JUMP | IN_USE ); // a press once
}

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
		/* every other clock of the user's: the server's starts again with each
		   map, so a time kept from the last map lies in this one's future.
		   A jump pressed at c1a1c's 100 s held every jump on c1a1d until
		   its own 100 s: the user stood under the catwalk rail at point
		   27, put on every run (K13 PC, the ten-a-second trace); a duck
		   held so keeps the user ducked. 0 is "none" or "long ago" to each */
		bot.pressed_until = bot.duck_until = bot.round_t = bot.tap_t = 0.0;
		bot.train_look_t = bot.swim_look_t = bot.ride_still_t = bot.arm_t = 0.0;
		bot.lift_t = bot.lift_use_t = bot.land_wait_t = bot.use_t = 0.0;
		bot.break_t = bot.grab_since = bot.enemy_since = bot.walk_t = bot.fine_jump_t = 0.0;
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
		/* (the runner's own way passes some pairs three times and more: Blast
		   Pit's silo and its lower tunnels, c1a4i and c1a4b, K13 PC dc) */
		if( ways >= ( ghost.n > 0 ? 7 : 4 ) && Bot_Next( ) && !Q_stricmp( bot.to, bot.from ))
		{
			Bot_Say( "rp-bot: going round: %s and %s lead only to each other (entered a fourth time); the run ends\n",
				bot.map, bot.from );
			Cbuf_AddText( "quit\n" );
			bot.to[0] = 0;
			return;
		}
		if( ways >= ( ghost.n > 0 ? 6 : 3 ) && Bot_Next( ) && Q_stricmp( bot.to, bot.from ))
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
	/* in the water, carried past points (a current, a sink): on from the
	   furthest along of the next 8 within 256 units in a clear line from
	   the user (round no corner), looked for each second. The user never
	   lands in water, so the rule above never saw it: c2a4b's pipe
	   carried the user 750 units past point 24 to beside point 29's
	   ladder, and the bot swam back for 24 until put on, five times (K13
	   PC) */
	if( me->v.waterlevel >= 2 && bot.have && now - bot.swim_look_t >= 1.0 )
	{
		int   best = -1;
		float bd = 0.0f;

		bot.swim_look_t = now;
		for( int i = bot.at + 1; i < bot.n && i <= bot.at + 8; i++ )
		{
			float   dx = bot.p[i].x - me->v.origin[0], dy = bot.p[i].y - me->v.origin[1];
			float   dz = bot.p[i].z - ( me->v.origin[2] + me->v.mins[2] );
			float   d = dx * dx + dy * dy + dz * dz;
			vec3_t  pt = { bot.p[i].x, bot.p[i].y, bot.p[i].z + 18.0f };
			trace_t tr;

			if( d >= 256.0f * 256.0f )
				continue;
			tr = SV_Move( me->v.origin, vec3_origin, vec3_origin, pt, MOVE_NOMONSTERS, (edict_t *)me, false );
			if( tr.fraction >= 1.0f && !tr.startsolid )
			{
				bd = d;
				best = i;
			}
		}
		if( best > bot.at )
		{
			Bot_Say( "rp-bot: on %s carried in the water: the route rejoined at point %d of %d (%.0f units from him), not %d\n",
				bot.map, best + 1, bot.n, sqrtf( bd ), bot.at + 1 );
			bot.at = best;
			bot.best_d = 1e9f;
			bot.best_t = bot.point_t = now;
		}
	}
	bot.in_air = !( me->v.flags & FL_ONGROUND ) && me->v.waterlevel == 0 && me->v.velocity[2] < -300.0f;
	/* a change made by putting the user in its trigger that didn't take */
	if( bot.chg_t > 0.0 && now - bot.chg_t > 3.0 )
	{
		bot.chg_t = 0.0;
		/* with the trigger's landmark, the transition the game makes
		   (changelevel2: the player carried over with the suit and
		   weapons); the plain console change loads the map new and they
		   were gone, c2a4e to c2a4f, the rest of pc23 suitless (K13 PC) */
		Bot_Say( "rp-bot: on %s the level change's trigger didn't take: changed level to %s%s%s\n", bot.map, bot.to,
			bot.chg_lm[0] ? " by its landmark " : "", bot.chg_lm );
		/* from the route's last point, where the runner changed level: from
		   inside the trigger's box (high in c2a4e's lift shaft) the
		   landmark set the user down in c2a4f inside its own change back,
		   and the two maps swapped the user for an hour, 560 put-ons (K13
		   PC pc24) */
		if( bot.chg_lm[0] && bot.n > 0 )
		{
			vec3_t at;

			Bot_Centre( &bot.p[bot.n - 1], 0.0f, at );
			Bot_PutOn( me, &bot.p[bot.n - 1], at );
		}
		if( bot.chg_lm[0] )
			Cbuf_AddText( va( "changelevel2 %s %s\n", bot.to, bot.chg_lm ));
		else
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
		/* -rpbotarm, a map test from a save only (never a whole run): a
		   save made weaponless (several are: c1a3d, c1a4i) is given what a
		   whole run carries by c1a1, the suit, crowbar and pistol, so a
		   crate or a barnacle is met as the run meets it (K13 PC: c1a4i's
		   ladder crate "still whole, holding nothing") */
		/* (and one made by the speedrun, past the crowbar it never took) */
		if( Sys_CheckParm( "-rpbotarm" ) && ( me->v.weapons & ~( 1u << 31 )) && !( me->v.weapons & ( 1u << 1 )) && Q_strncmp( bot.map, "c0", 2 ) && Q_strncmp( bot.map, "c1a0", 4 ))
			Cbuf_AddText( "give weapon_crowbar\ngive weapon_9mmhandgun\ngive ammo_9mmclip\n" );
		if( Sys_CheckParm( "-rpbotarm" ) && ( !Q_strncmp( bot.map, "c4", 2 ) || !Q_strncmp( bot.map, "c5", 2 )) && !Bot_LongJump( ))
			Cbuf_AddText( "give item_longjump\n" );
		/* (and Xen's pull, which c4a1 and c4a2 set and a whole run keeps:
		   c4a1e's save had Earth's, and the user jumped 30 short) */
		if( Sys_CheckParm( "-rpbotarm" ) && !Q_strncmp( bot.map, "c4a1", 4 ) && ( me->v.gravity == 0.0f || me->v.gravity == 1.0f ))
			me->v.gravity = 0.6f;
		if( Sys_CheckParm( "-rpbotarm" ) && !( me->v.weapons & ~( 1u << 31 )))
			Cbuf_AddText( "give item_suit\ngive weapon_crowbar\ngive weapon_9mmhandgun\ngive ammo_9mmclip\ngive ammo_9mmclip\n" );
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
	/* (-rpbotfine: ten a second, with the speed, the point the user
	   heads for and whether the user stands, so a fall is read
	   frame by frame: the once-a-second line can't show how the
	   user left a ledge) */
	{
		if( bot_fine < 0 )
			bot_fine = Sys_CheckParm( "-rpbotfine" ) ? 1 : 0;
		if( now - bot.walk_t >= ( bot_fine ? 0.1 : 1.0 ) || now < bot.walk_t )
		{
			bot.walk_t = now;
			if( bot_fine > 0 )
				Bot_Say( "rp-bot: walk %s %.0f %.0f %.0f v %.0f %.0f %.0f pt %d %s%s why %d\n", bot.map, me->v.origin[0], me->v.origin[1], me->v.origin[2],
					me->v.velocity[0], me->v.velocity[1], me->v.velocity[2], bot.at + 1,
					( me->v.flags & FL_ONGROUND ) ? "ground" : "air", ( me->v.flags & FL_DUCKING ) ? " ducked" : "", bot.why );
			else
				Bot_Say( "rp-bot: walk %s %.0f %.0f %.0f\n", bot.map, me->v.origin[0], me->v.origin[1], me->v.origin[2] );
		}
	}
	/* (1: this frame went no further than the fights and waits before
	   the route's next point) */
	bot.why = 1;
	if( now - bot.beat_t >= ( now - bot.t0 <= 10.0 ? 2.0 : 30.0 ))
	{
		bot.beat_t = now;
		Bot_Say( "rp-bot: on %s %.0f s in, point %d of %d, at (%.0f %.0f %.0f), %d assists\n", bot.map, now - bot.t0,
			bot.at + 1, bot.n, me->v.origin[0], me->v.origin[1], me->v.origin[2], bot.assists );
		/* stuck 30 s or more: the nearest living monster within 1,024 and
		   what it is doing, as a map's script often waits on one (c0a0e's
		   tram door waits on Barney's walk to its button: 240 s every run,
		   the door shut, K13 PC) */
		if( now - bot.best_t > 30.0 )
		{
			const edict_t *m = NULL;
			float          md = 1024.0f;

			for( int i = 1; i < svgame.numEntities; i++ )
			{
				const edict_t *e = &svgame.edicts[i];

				if( !e->free && ( e->v.flags & FL_MONSTER ) && e->v.deadflag == DEAD_NO
					&& VectorDistance( e->v.origin, me->v.origin ) < md )
				{
					md = VectorDistance( e->v.origin, me->v.origin );
					m = e;
				}
			}
			if( m )
				Bot_Say( "rp-bot: on %s the nearest monster: %s %s at (%.0f %.0f %.0f), %.0f away, sequence %d, moving %.0f\n",
					bot.map, SV_ClassName( m ), SV_GetString( m->v.targetname ), m->v.origin[0], m->v.origin[1],
					m->v.origin[2], md, m->v.sequence, VectorLength( m->v.velocity ));
		}
	}
	/* never stuck forever, whatever holds the user (fights that keep coming,
	   a route that loops, a level change that didn't take): 5 minutes
	   with no new route point, 45 on one map in all, or a forced change
	   that left the user here 30 s on, goes on to the map its route
	   leads to, counted and logged. Counted from the last point, not the
	   map's start: a flat 15 minutes cut c3a2a's 370-point route 5
	   points from its end while the user was still making ground (K13,
	   2026-12-22) */
	{
		/* (new ground made on the track counts as a point: led the length of
		   c2a5f by it, the user was cut off at 301 s with the guard
		   beside the user, on the way to the last gate, K13 PC du) */
		static string of;
		static int    top;

		if( Q_strcmp( of, bot.map ) || now - bot.t0 < 1.0 )
		{
			Q_strncpy( of, bot.map, sizeof( of ));
			top = -1;
		}
		/* (this map's own track only: the place left over from the map
		   before stood as the furthest, and nothing on c2a5f counted
		   after, 301 s, K13 PC fw) */
		if( ghost.on && ghost.tr >= 0 && !Q_stricmp( ghost.map, bot.map ) && ghost.at > top + 20 )
		{
			top = ghost.at;
			bot.point_t = now;
		}
	}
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
	/* (the last boss's map has no route to its end, only the fight the
	   track says where to stand for) */
	if( !bot.have && !Q_strcmp( bot.map, "c4a3" ) && Ghost_Drive( me, now ))
	{
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		bot.best_t = now;
		return;
	}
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

	/* the runner's track steers the user where it can (K13): the route's
	   keys let go, its point kept up with the user for its clocks */
	{
		static int was;
		int        on = Ghost_Drive( me, now );

		/* handed back: the route rejoined where the user is (ahead first),
		   never where it was when the runner's track took the user.
		   Left on its old point the route walked the user back to it,
		   put on 1,523 units at c1a0d, 3,306 at c1a1c (K13 PC) */
		if( was && !on && bot.have && !Bot_Rejoin( me, bot.at, bot.n, "handed back by the runner's track" ))
			Bot_Rejoin( me, 0, bot.at, "handed back by the runner's track" );
		was = on;
	}
	/* stood on one spot 10 s with the track steering: which rule holds the
	   user, said (c2a4e: 5 minutes twice without a word, K13 PC) */
	{
		static vec3_t still_at;
		static double still_t, still_say;

		if( !ghost.on || still_t > now || VectorDistance( still_at, me->v.origin ) > 8.0f )
		{
			VectorCopy( me->v.origin, still_at );
			still_t = still_say = now;
		}
		else if( now - still_say >= 10.0 )
		{
			still_say = now;
			Bot_Say( "rp-bot: on %s still %.0f s at (%.0f %.0f %.0f), his frame %d, held by line %d; wait %d, back %d, plan %d of %d, two %d, lead %d\n", bot.map,
				now - still_t, me->v.origin[0], me->v.origin[1], me->v.origin[2], ghost.tr < 0 ? -1 : ghost.at - ghost.start[ghost.tr], ghost.on,
				ghost.wait_t ? 1 : 0, ghost.back, plan.at, plan.n, two.on, ghost.lead_s );
		}
	}
	if( ghost.on )
	{
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		Bot_Hold( "duck", &bot.ducking, 0 );
		Bot_Hold( "attack", &bot.attacking, 0 );
		while( bot.at < bot.n - 1 && VectorDistance( feet, (float *)&bot.p[bot.at] ) < 64.0f )
		{
			bot.at++;
			bot.point_t = now;
		}
		bot.best_t = now;
		bot.why = __LINE__;
		return;
	}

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
	/* a jump due first: no fight starts, and one under way waits, while the
	   next point is a jump's landing within 300 across. A player makes
	   the leap and then turns; c1a1c's catwalk jump came as a bullsquid
	   was fought, the jump never made and the scripted catwalk dropped
	   the user, every run (K13 PC) */
	int jump_due = 0;

	if( bot.at < bot.n && bot.p[bot.at].act == ACT_JUMP )
	{
		float jx = bot.p[bot.at].x - me->v.origin[0], jy = bot.p[bot.at].y - me->v.origin[1];

		jump_due = jx * jx + jy * jy < 300.0f * 300.0f;
		if( jump_due )
			bot.enemy = 0;
	}
	if( !jump_due && !bot.enemy && !bot.no_fights )
	{
		bot.enemy = Bot_Enemy( eye );
		if( bot.enemy )
		{
			bot.enemy_since = now;
			Bot_Arm( me );
			Bot_Say( "rp-bot: fighting a %s on %s with %s\n", SV_ClassName( &svgame.edicts[bot.enemy] ), bot.map,
				SV_GetString( me->v.weaponmodel )[0] ? SV_GetString( me->v.weaponmodel ) + 9 : "nothing" );
		}
	}
	else if( bot.enemy && now - bot.arm_t >= 5.0 )
		Bot_Arm( me );
	if( bot.enemy )
	{
		edict_t *e = &svgame.edicts[bot.enemy];
		vec3_t  mid;

		VectorAverage( e->v.absmin, e->v.absmax, mid );
		Bot_Face( eye, mid, 1 );
		Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
		Bot_Hold( "back", &bot.backing, 0 );
		Bot_Hold( "attack", &bot.attacking, 1 );
		/* kept on the floor: let go of the keys the user still slides, and
		   c1a3d's first sentry was fought sliding 200 units off the ledge
		   at its start, 500 down, put on 597 (K13 PC, the trace). A lip
		   coming along the slide (no floor where a quarter second takes
		   the user), the user presses against it with whichever keys
		   point that way from where the user aims, as a player backs off
		   an edge while firing */
		{
			float vx = me->v.velocity[0], vy = me->v.velocity[1], vs = sqrtf( vx * vx + vy * vy );

			if(( me->v.flags & FL_ONGROUND ) && vs > 40.0f )
			{
				vec3_t  a0, a1;
				trace_t tr;
				float   ahead = 24.0f + vs * 0.25f;

				a0[0] = me->v.origin[0] + ahead * vx / vs;
				a0[1] = me->v.origin[1] + ahead * vy / vs;
				a0[2] = me->v.origin[2] + 2.0f;
				VectorCopy( a0, a1 );
				a1[2] -= 42.0f;
				tr = SV_Move( a0, me->v.mins, me->v.maxs, a1, MOVE_NOMONSTERS, me, false );
				if( !tr.startsolid && tr.fraction >= 1.0f )
				{
					Bot_Brake( me );
					if( bot.edge_said != bot.enemy )
						Bot_Say( "rp-bot: on %s sliding toward a drop while fighting: braking\n", bot.map );
					bot.edge_said = bot.enemy;
				}
				else
					Bot_RoundOff( );
			}
			else
				Bot_RoundOff( );
		}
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
		/* the floor point a ladder's top leads to is reached on that floor,
		   not passed over in the air: c1a1d's first ladder, its top's
		   floor point 10 across, passed in the leap off the ladder's top
		   (173 a second on, 31 up), the next point aimed at and the
		   crawl's mouth flown over, fallen 200 every run (K13 PC, the
		   ten-a-second trace); aimed at till the user stands there, air
		   control turns the user back onto it */
		/* (the floor points within 3 after the top, in the air: the trace
		   showed points 14 and 15 both passed so. On the ladder
		   still, its top's point is reached as before: held there,
		   the user hung on c1a2b's ladders, put on five times) */
		/* (and on the ladder, a floor point is reached once the feet are up
		   to its floor: the step's 24 let c1a1d's points 14 and 15 go
		   with the feet 18 under the crawl's floor, and the user aimed
		   on over the gap; the trace, K13 PC) */
		int off_ladder = me->v.movetype == MOVETYPE_FLY && p->act != ACT_CLIMB && p->act != ACT_SWIM && dz > 4.0f;

		if( p->act != ACT_CLIMB && p->act != ACT_SWIM && !( me->v.flags & FL_ONGROUND ) && me->v.movetype != MOVETYPE_FLY && me->v.waterlevel < 2 )
			for( int k = bot.at - 1; k >= 0 && k >= bot.at - 3; k-- )
				if( bot.p[k].act == ACT_CLIMB )
				{
					off_ladder = 1;
					break;
				}

		if((( p->act == ACT_DROP || p->act == ACT_SLIDE ) && dxy < 48.0f && dz > -40.0f )
			|| ( dxy < 32.0f && !off_ladder && (( p->act == ACT_CLIMB || p->act == ACT_SWIM ) ? fabsf( dz ) < 48.0f : ( dz < 24.0f && dz > -40.0f )))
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
							{ bot.why = __LINE__; return; }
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
			bot.yield_n = 0;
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
					{ bot.why = __LINE__; return; }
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
			{ bot.why = __LINE__; return; }
		}

		/* progress, or riding something that moves (a lift, a train) */
		riding = Bot_Riding( );

		/* a lift the route doesn't take, rising under the user: off it, a jump
		   toward the point while it is still low, as a player steps off a
		   platform the user didn't mean to ride. Only when no point of the
		   next 3 is a lift's or over the feet, and it has carried the user
		   under 48 (c2a4a: walking over a platform the speedrunner
		   crossed, the user rode it 190 up and was put back down, K13 PC
		   pc15). Never off a train (func_train, func_tracktrain: the
		   intro's tram climbs) */
		if( riding == 2 && me->v.groundentity && me->v.groundentity->v.velocity[2] > 1.0f
			&& Q_strncmp( SV_GetString( me->v.groundentity->v.classname ), "func_t", 6 ) // trains carry the route
			&& ( me->v.flags & FL_ONGROUND ) && now >= bot.pressed_until )
		{
			int ours = 0;

			for( int k = bot.at; k < bot.n && k <= bot.at + 2 && !ours; k++ )
				ours = bot.p[k].act == ACT_LIFT || bot.p[k].z > feet[2] + 18.0f;
			if( !ours && feet[2] - p->z < 48.0f )
			{
				bot.pressed_until = now + 0.6;
				Bot_Face( eye, to, 0 );
				Bot_Hold( "forward", &bot.forward, 1 );
				Cbuf_AddText( "+jump\nwait\n-jump\n" );
				if( bot.blocked_said != 5 )
					Bot_Say( "rp-bot: on %s a %s rising under him the route doesn't ride: jumped off toward point %d\n",
						bot.map, SV_GetString( me->v.groundentity->v.classname ), bot.at + 1 );
				bot.blocked_said = 5;
				riding = 0;
			}
		}

		/* a train the user drives (func_tracktrain without "no control":
		   c1a4's ring, the rails of c2a2): a player takes its controls
		   with use and moves its speed a notch with each press of
		   forward or back (CBasePlayer's train controls, a quarter of
		   its top speed a notch). The user stops walking, faces the
		   point, and taps: forward while it stands (use when a tap moves
		   nothing: the controls taken), more while it brings the user
		   closer, back while it takes unattended (slower, then
		   reversed). The route's points along the track are passed as
		   before (K13 PC: c1a4's runner drove the tram round the ring;
		   the bot walked under its route, put on 18 times) */
		{
			const edict_t *g = me->v.groundentity;

			/* a train carries the user past points the user can't walk to: once a second, the
			   nearest of the next 12 points, if nearer than the one the user heads for
			   and within 256, becomes it. c2a3: the user came aboard the crash train past
			   point 1, drove toward point 2 behind the user, and the train ran its track
			   to the wreck below while the runner stepped off at point 14 into the water;
			   240 s and a rescue (K13 PC pc20) */
			/* (a train that moves only: c1a4k's lift stood at the floor with
			   the user on it, the next points up its shaft, and the jump
			   ahead skipped the button its leg ends at; the user stood
			   on it for good, put on 38 times up the shaft, K13 PC pc24.
			   Nor past a leg's last point: its end, a press or a wait,
			   is what moves the train) */
			if( g && !g->free && !Q_strncmp( SV_GetString( g->v.classname ), "func_t", 6 ) && now >= bot.train_look_t
				&& ( VectorLength( g->v.velocity ) > 1.0f || VectorLength( g->v.avelocity ) > 1.0f ))
			{
				int   bi = bot.at;
				float bd2 = 1e18f;

				bot.train_look_t = now + 1.0;
				for( int k = bot.at; k < bot.n && k <= bot.at + 12; k++ )
				{
					if( k > bot.at && bot.p[k - 1].last )
						break;
					float ex = bot.p[k].x - feet[0], ey = bot.p[k].y - feet[1], ez = bot.p[k].z - feet[2];
					float dd2 = ex * ex + ey * ey + ez * ez;

					if( dd2 < bd2 )
					{
						bd2 = dd2;
						bi = k;
					}
				}
				/* within 256 of the user only: a long ride's route can trail far
				   behind the train (c0a0d's tram, 474 points: points 1,800
				   off taken a dozen at a time, K13 PC) */
				if( bi > bot.at && bd2 < 256.0f * 256.0f )
				{
					Bot_Say( "rp-bot: on %s the %s carried him on: the route rejoined at point %d of %d (%.0f units from him), not %d\n",
						bot.map, SV_GetString( g->v.classname ), bi + 1, bot.n, sqrtf( bd2 ), bot.at + 1 );
					bot.at = bi;
					bot.best_d = 1e9f;
					bot.best_t = now;
					bot.drive_t = 0;
					{ bot.why = __LINE__; return; }
				}
			}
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
				{ bot.why = __LINE__; return; }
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
			{
				const edict_t *g = me->v.groundentity;

				Bot_Say( "rp-bot: on %s a ride (%s %s) brought him no closer to point %d in 240 s\n", bot.map,
					g ? SV_GetString( g->v.classname ) : "?", g ? SV_GetString( g->v.targetname ) : "", bot.at );
			}
			Bot_Assist( p, d );
			bot.best_t = now;
			bot.best_d = 1e9f;
			{ bot.why = __LINE__; return; }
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
				{ bot.why = __LINE__; return; }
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
					{ bot.why = __LINE__; return; }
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
				{ bot.why = __LINE__; return; }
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
		/* (not a slide: the runner's slide is a fall caught by a ladder
		   or a slope, stepped off, not leapt; c1a0a's shaft ladder, 2
		   units thick, 306 across and 517 down: jumped at, missed, fallen
		   to the shaft's floor, put on every run, K13 PC) */
		if(( me->v.flags & FL_ONGROUND ) && me->v.waterlevel < 2 && p->act != ACT_CLIMB && p->act != ACT_SWIM
			&& p->act != ACT_LIFT && p->act != ACT_SLIDE && dxy > 48.0f && !riding )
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

				/* and further on, as far as a sixth of a second at the speed: a
				   ramp down to the lip took the user off the ground at
				   full speed before the 20-unit look saw the drop, and in
				   the air there is no jump (c1a1d's point 29, 245 across
				   and in reach: fell 400, every run; the trace, K13 PC).
				   The far look only jumps one in reach, never puts on */
				float   sp = sqrtf( me->v.velocity[0] * me->v.velocity[0] + me->v.velocity[1] * me->v.velocity[1] );
				int     far_gap = 0;
				trace_t tf;

				if( sp > 150.0f && dxy > 20.0f + sp / 6.0f )
				{
					vec3_t f0, f1;

					f0[0] = me->v.origin[0] + ( 20.0f + sp / 6.0f ) * ( to[0] - feet[0] ) / dxy;
					f0[1] = me->v.origin[1] + ( 20.0f + sp / 6.0f ) * ( to[1] - feet[1] ) / dxy;
					f0[2] = me->v.origin[2] + 2.0f;
					VectorCopy( f0, f1 );
					f1[2] -= 2.0f + Q_max( h, 0.0f ) + 72.0f;
					tf = SV_Move( f0, me->v.mins, me->v.maxs, f1, MOVE_NOMONSTERS, me, false );
					far_gap = !tf.startsolid && tf.fraction >= 1.0f;
					if( far_gap )
					{
						int fc = SV_PointContents( tf.endpos );

						far_gap = fc != CONTENTS_WATER && fc != CONTENTS_SLIME && fc != CONTENTS_LAVA;
					}
				}
				float up0 = Bot_LongJump( ) ? 299.0f : 268.0f;
				float reach0 = ( Bot_LongJump( ) ? 560.0f : 320.0f ) * ( up0 + sqrtf( up0 * up0 + 1600.0f * Q_max( h, -44.0f ))) / 800.0f;

				if(( !tr.startsolid && tr.fraction >= 1.0f ) || ( far_gap && dxy <= reach0 ))
				{
					int c = tr.fraction >= 1.0f && !tr.startsolid ? SV_PointContents( tr.endpos ) : CONTENTS_EMPTY;

					if( c != CONTENTS_WATER && c != CONTENTS_SLIME && c != CONTENTS_LAVA )
					{
						float up = Bot_LongJump( ) ? 299.0f : 268.0f, across = Bot_LongJump( ) ? 560.0f : 320.0f;
						float t = ( up + sqrtf( up * up + 1600.0f * Q_max( h, -44.0f ))) / 800.0f;
						float reach = across * t;

						if( dxy <= reach )
						{
							/* (on the ground again, a jump 0.15 s after the last
							   press: c1a1d's rail hop at point 27 held the
							   gap's jump 0.25 s later, the 3 frames it was
							   in reach, and the user ran off the lip; the
							   trace, K13 PC) */
							if( now >= bot.pressed_until - 0.35 )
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
							{ bot.why = __LINE__; return; }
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
				{ bot.why = __LINE__; return; }
			}
		}

		/* a jump or a drop whose landing isn't there now (a platform
		   that comes and goes): the user waits at the edge, 30 s
		   at most */
		if(( p->act == ACT_JUMP || p->act == ACT_DROP || p->act == ACT_SLIDE || p->act == ACT_LIFT ) && dxy > 48.0f
			&& dxy < 256.0f && ( me->v.flags & FL_ONGROUND ) && bot.land_go != bot.at + 1
			&& !( Bot_LandingThere( me, p, dxy / 250.0f + 0.3f ) && ( bot.land_go = bot.at + 1 ))
			/* (only a landing something moving comes to, or a lift's: a
			   still landing the trace misses, a ledge's lip or a vent's
			   mouth, won't come by waiting; c2a3b's point 133, a vent 62
			   up, was waited at for 615 s, the run-up's back key held
			   through the wait, 250 off the route, K13 PC pc24) */
			&& ( p->act == ACT_LIFT || bot_land_mover )
			/* (from the takeoff only, the feet within 64 under the point before,
			   and once a point: c2a4a's vats, fallen into the pit between
			   them 156 under the takeoff, the user waited there for a vat
			   30 s at a time, each wait the stall clock's restart, till the
			   map was forced on after 407 s, K13 PC) */
			&& ( bot.at == 0 || feet[2] > bot.p[bot.at - 1].z - 64.0f || p->act == ACT_LIFT )
			&& !( bot.land_waited == bot.at + 1 && now - bot.land_wait_t >= 30.0 ))
		{
			/* a lift's top, far over the user, and the lift's own button a few
			   points on at the height: the button first, as a player
			   steps on and presses (the taught route wrote the ride's top
			   before the button pressed for it: c1a3d's point 141, the
			   user waited 30 s under it, was put 663 up in mid air and
			   fell through the change into c1a3a and straight back, a
			   loop of 8 put-ons a time, K13 PC pc22) */
			if( p->act == ACT_LIFT && p->z - feet[2] > 64.0f )
			{
				for( int k = bot.at + 1; k < bot.n && k <= bot.at + 4; k++ )
				{
					const botpoint_t *q = &bot.p[k];

					if( fabsf( q->z - feet[2] ) < 48.0f && q->last && bot.leg[q->leg].end == END_USE )
					{
						Bot_Say( "rp-bot: on %s point %d is a lift's top %.0f over him: its button at point %d first\n",
							bot.map, bot.at + 1, p->z - feet[2], k + 1 );
						bot.at = k;
						bot.best_d = 1e9f;
						bot.best_t = now;
						bot.land_wait_t = 0.0;
						bot.land_said = 0;
						{ bot.why = __LINE__; return; }
					}
				}
			}
			/* the 30 s are the point's, whole: a wait broken off (the
			   footing lost a moment, on a vat that bobs) goes on from
			   where it was, not from nothing */
			if( bot.land_waited != bot.at + 1 || !bot.land_wait_t || now < bot.land_wait_t )
			{
				bot.land_waited = bot.at + 1;
				bot.land_wait_t = now;
			}
			if( now - bot.land_wait_t < 30.0 )
			{
				if( !bot.land_said )
					Bot_Say( "rp-bot: on %s point %d's landing isn't there: waiting for it\n", bot.map, bot.at + 1 );
				bot.land_said = 1;
				bot.best_t = now;
				bot.runup_t = 0.0;
				bot.round_side = 0;
				bot.blocked_said = 0;
				Bot_BreakDone( );
				Bot_Brake( me );
				{ bot.why = __LINE__; return; }
			}
		}
		else
		{
			bot.land_said = 0;
		}

		/* a door opening ahead, near: the user waits still for
		   it, not side-stepping off the way */
		if( door == 2 && dxy < 128.0f )
		{
			Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
			{ bot.why = __LINE__; return; }
		}

		/* a ride under way, its next point far across: the user stands and
		   rides (walking on inside the tram, as a person wouldn't, took
		   the user to its walls and doors) */
		if( riding && dxy > 256.0f )
		{
			Bot_Hold( "forward", &bot.forward, 0 ); Bot_RoundOff( );
			{ bot.why = __LINE__; return; }
		}

		/* a point straight over the user (within 24 across, over a step up), not
		   a ladder's: the way on is across, where the route goes next, so
		   the user faces the first of the next 4 points 32 or more across
		   from it, and jumps and moves that way. Aimed at the point itself
		   the user stepped side to side under it (c1a2's vent climb at (850
		   -408): up 32 and west, the points 70 and 71 over where the user
		   stood; put on four times, K13 PC pc16) */
		if( dxy < 24.0f && dz > 18.0f && p->act != ACT_CLIMB && me->v.movetype != MOVETYPE_FLY && me->v.waterlevel < 2 )
		{
			for( int k = bot.at + 1; k < bot.n && k <= bot.at + 4; k++ )
			{
				float kx = bot.p[k].x - p->x, ky = bot.p[k].y - p->y;

				if( kx * kx + ky * ky >= 32.0f * 32.0f )
				{
					to[0] = bot.p[k].x;
					to[1] = bot.p[k].y;
					dxy = sqrtf(( to[0] - feet[0] ) * ( to[0] - feet[0] ) + ( to[1] - feet[1] ) * ( to[1] - feet[1] ));
					break;
				}
			}
		}

		/* how: a climb or a swim aimed from the feet, as its point is a place
		   for the feet (K13, the emulator's c1a1d: aimed from the eyes
		   at a ladder's top, 64 units above the feet, the eyes came
		   level with it while the feet were still 30 under, and on a
		   ladder looking down climbs down: the user hung there until put
		   on, three ladders in the one map) */
		/* (in the air as well: a jump or a slide onto a ladder is caught
		   only by the hull meeting its brush, 2 units thick on c1a2b's
		   shaft; aimed at the runner's point, up to 16 off it, the
		   user fell past four ladders in a row, put on at each, K13 PC
		   pc22) */
		/* (and a slide or drop that lands on a ladder, its climb's point
		   within 32: c1a2b's point 64, the slide down onto the shaft's
		   first ladder, aimed at the slide's point the user fell past it;
		   aimed from the floor too, within 128, at the ladder's middle,
		   so the user leaves the lip lined up with it: aimed only once
		   falling the user came down 31 north of it, past air control,
		   every time) */
		/* climbing up into something breakable (a crate over a ladder's top), the
		   user breaks it from the ladder, still on it, as a player swings up
		   at it: c1a4i's ladder ends under crates (func_breakable, a fall of
		   them the trigger by the top lets go), the user hung 104 under the
		   top till put on, every run (K13 PC pc23, pc24) */
		/* standing on a breakable whose floor the point is on (48 under the
		   user on c2a5w's crate, put on there "raised clear"), the user
		   breaks it underfoot, as the runner broke it to go on */
		if(( me->v.flags & FL_ONGROUND ) && me->v.groundentity && dz < -24.0f && dxy < 64.0f
			&& !Q_strcmp( SV_ClassName( me->v.groundentity ), "func_breakable" ))
		{
			vec3_t down = { 0.0f, 0.0f, -1.0f };

			if( Bot_BreakAhead( me, down, now ))
			{
				Bot_Hold( "forward", &bot.forward, 0 );
				{ bot.why = __LINE__; return; }
			}
		}
		/* (and stepping off its top toward the point, a crate there: the
		   same ladder's top has one in front, the user bobbed at it,
		   put on) */
		if( me->v.movetype == MOVETYPE_FLY && ( dz > 16.0f || dxy > 16.0f ))
		{
			vec3_t up = { 0.0f, 0.0f, 1.0f };

			if( dz <= 16.0f )
				VectorSet( up, ( to[0] - feet[0] ) / dxy, ( to[1] - feet[1] ) / dxy, 0.0f );
			if( Bot_BreakAhead( me, up, now ))
			{
				Bot_Hold( "forward", &bot.forward, 0 );
				Bot_Hold( "back", &bot.backing, 0 );
				{ bot.why = __LINE__; return; }
			}
		}
		/* climbing with the head under a ceiling (the shaft's opening is
		   beside the user, not over the user), the user moves along the
		   ladder toward its middle, the distance off its face kept, till
		   the way up is open, as a player sidesteps on a ladder: c1a4i's
		   point 50 is on the slab's edge over the ladder, and the user
		   hung 16 short of the opening, climbing into the slab, put on
		   every run (K13 PC) */
		if( me->v.movetype == MOVETYPE_FLY && dz > 16.0f )
		{
			vec3_t  a1;
			trace_t tr;

			VectorCopy( me->v.origin, a1 );
			a1[2] += 18.0f;
			tr = SV_Move( me->v.origin, me->v.mins, me->v.maxs, a1, MOVE_NOMONSTERS, me, false );
			if( tr.fraction < 1.0f )
			{
				const edict_t *lad = NULL;
				float          best = 64.0f;

				for( int i = 1; i < svgame.numEntities; i++ )
				{
					const edict_t *e = &svgame.edicts[i];
					float          ox, oy;

					if( e->free || Q_strcmp( SV_GetString( e->v.classname ), "func_ladder" ))
						continue;
					ox = Q_max( 0.0f, Q_max( e->v.absmin[0] - me->v.origin[0], me->v.origin[0] - e->v.absmax[0] ));
					oy = Q_max( 0.0f, Q_max( e->v.absmin[1] - me->v.origin[1], me->v.origin[1] - e->v.absmax[1] ));
					if( me->v.origin[2] < e->v.absmin[2] - 40.0f || me->v.origin[2] > e->v.absmax[2] + 40.0f || ox + oy >= best )
						continue;
					best = ox + oy;
					lad = e;
				}
				if( lad )
				{
					vec3_t over;
					int    thin_x = lad->v.absmax[0] - lad->v.absmin[0] < lad->v.absmax[1] - lad->v.absmin[1];

					VectorCopy( me->v.origin, over );
					if( thin_x )
						over[1] = 0.5f * ( lad->v.absmin[1] + lad->v.absmax[1] );
					else
						over[0] = 0.5f * ( lad->v.absmin[0] + lad->v.absmax[0] );
					if( fabsf( over[0] - me->v.origin[0] ) + fabsf( over[1] - me->v.origin[1] ) > 2.0f )
					{
						if( bot.ceil_said != bot.at )
							Bot_Say( "rp-bot: on %s a ceiling over him on the ladder before point %d: along it to its middle\n", bot.map, bot.at + 1 );
						bot.ceil_said = bot.at;
						over[2] = me->v.origin[2] + 8.0f;
						Bot_Face( me->v.origin, over, 1 );
						Bot_Hold( "forward", &bot.forward, 1 );
						Bot_Hold( "back", &bot.backing, 0 );
						{ bot.why = __LINE__; return; }
					}
				}
			}
		}
		const botpoint_t *lp = p->act == ACT_CLIMB ? p : NULL;

		if(( p->act == ACT_SLIDE || p->act == ACT_DROP ) && bot.at + 1 < bot.n && bot.p[bot.at + 1].act == ACT_CLIMB
			&& fabsf( bot.p[bot.at + 1].x - p->x ) < 32.0f && fabsf( bot.p[bot.at + 1].y - p->y ) < 32.0f
			&& ( !( me->v.flags & FL_ONGROUND ) || dxy < 128.0f ))
			lp = &bot.p[bot.at + 1];
		/* (a jump onto a ladder, its climb within 3 points and 48 across:
		   in the air, the ladder's middle) */
		if( !lp && p->act == ACT_JUMP && !( me->v.flags & FL_ONGROUND ))
			for( int k = bot.at + 1; k < bot.n && k <= bot.at + 3; k++ )
				if( bot.p[k].act == ACT_CLIMB && fabsf( bot.p[k].x - p->x ) < 48.0f && fabsf( bot.p[k].y - p->y ) < 48.0f )
				{
					lp = &bot.p[k];
					break;
				}
		if( lp && me->v.movetype != MOVETYPE_FLY && ( me->v.waterlevel < 2 ))
		{
			vec3_t lad;

			float lx, ly;

			/* on the ground for a climb: into the ladder first (over its
			   box already, at the point as before) */
			if( Bot_LadderFoot( lp, feet, lad, lp != p ) && ( lx = lad[0] - feet[0], ly = lad[1] - feet[1], lx * lx + ly * ly >= 1.0f ))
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
		/* in the air the user steers as a player air-strafes: HL's air control
		   adds speed only along a wished way the speed along is under 30
		   (PM_AirAccelerate), so facing the landing while already flying
		   at it does nothing, and a drift across never goes (c1a2b's slide
		   onto the shaft ladder: 35 a second across, kept from the lip to
		   the floor, 31 past the ladder every run; the ten-a-second trace,
		   K13 PC). The user faces the change the speed needs: the speed
		   that lands the user on the point when the user falls to its
		   height, less the speed the user has; under 20 off, the point as
		   before */
		if( !( me->v.flags & FL_ONGROUND ) && me->v.movetype != MOVETYPE_FLY && me->v.waterlevel < 2 && dxy > 4.0f )
		{
			vec3_t land;

			VectorCopy( to, land );
			if(( p->act == ACT_SLIDE || p->act == ACT_DROP ) && bot.at + 1 < bot.n && bot.p[bot.at + 1].act == ACT_CLIMB )
				Bot_LadderFoot( &bot.p[bot.at + 1], feet, land, 1 );
			else if( p->act == ACT_JUMP && lp && lp != p )
				Bot_LadderFoot( lp, feet, land, 1 );

			float vz = me->v.velocity[2], fall = feet[2] - land[2];
			float disc = vz * vz + 1600.0f * fall;
			float t = disc > 0.0f ? ( vz + sqrtf( disc )) / 800.0f : vz / 800.0f;

			t = Q_max( t, 0.1f );

			float ex = ( land[0] - feet[0] ) / t - me->v.velocity[0];
			float ey = ( land[1] - feet[1] ) / t - me->v.velocity[1];
			float vx = me->v.velocity[0], vy = me->v.velocity[1], vs = sqrtf( vx * vx + vy * vy );

			/* more speed along the flight is the one change air control
			   can't make (the speed along any wished way past 30 adds
			   nothing): that part dropped, the across part and any
			   braking are steered (c1a2b's slide: wanting 217 more
			   along, the wish pointed nearly along the flight and the
			   36 across stayed, the trace) */
			if( vs > 30.0f )
			{
				float par = ( ex * vx + ey * vy ) / vs;

				if( par > 0.0f )
				{
					ex -= par * vx / vs;
					ey -= par * vy / vs;
				}
			}

			if( ex * ex + ey * ey > 20.0f * 20.0f )
			{
				vec3_t way = { feet[0] + ex, feet[1] + ey, feet[2] };

				Bot_Face( feet, way, 0 );
			}
		}
		/* a low way ahead the standing hull doesn't fit and the ducked one
		   does: ducked into it for a second, renewed while it lasts, as a
		   player ducks under a low roof the route marks only at its mouth
		   (c1a1d's first ladder tops out into a crawl south and east, a
		   drop north: walked on standing, the user slid along the crawl's
		   edge and fell 200, every run, K13 PC pc11-pc16) */
		if(( me->v.flags & FL_ONGROUND ) && dxy > 8.0f && !( me->v.flags & FL_DUCKING ))
		{
			vec3_t fwd = { ( to[0] - feet[0] ) / dxy, ( to[1] - feet[1] ) / dxy, 0.0f };

			if( Bot_Clear( me, me->v.origin, 0.0f, fwd, 0.0f, 24.0f ) < 100 && Bot_ClearDucked( me, fwd, 0.0f, 24.0f ) >= 100 )
			{
				if( now >= bot.duck_until )
					Bot_Say( "rp-bot: on %s a low way before point %d: ducked\n", bot.map, bot.at + 1 );
				bot.duck_until = now + 1.0;
			}
		}
		Bot_Hold( "duck", &bot.ducking, p->low == 1 || now < bot.duck_until );
		/* giving way to one of the side (below): back, 2 s, then on */
		Bot_Hold( "forward", &bot.forward, now >= bot.yield_until );
		Bot_Hold( "back", &bot.backing, now < bot.yield_until );
		if( now < bot.yield_until )
			bot.best_t = now;
		Bot_Round( me, feet, to, dxy, riding, p, now );
		/* how near the landing the user jumps: 120, or where the route's runner
		   took off (the point before; a taught jump is written at its
		   landing) when that is further and the engine's jump reaches it
		   from the height (268 up, gravity 800, 320 across; the long jump's
		   299 and 560). c1a1c's catwalk is a scripted collapse: its
		   trigger_once lies between the runner's takeoff and the landing
		   219 on; jumped at 120 the user had already set it off and fell
		   200, every run (K13 PC) */
		bot.why = 0;
		float jump_at = 120.0f;

		if( p->act == ACT_JUMP && bot.at > 0 )
		{
			const botpoint_t *q = &bot.p[bot.at - 1];
			float seg = sqrtf(( p->x - q->x ) * ( p->x - q->x ) + ( p->y - q->y ) * ( p->y - q->y ));
			float up = Bot_LongJump( ) ? 299.0f : 268.0f, across = Bot_LongJump( ) ? 560.0f : 320.0f;
			float h = Q_max( feet[2] - p->z, -44.0f );
			float reach = across * ( up + sqrtf( up * up + 1600.0f * h )) / 800.0f;

			jump_at = Q_max( 120.0f, Q_min( seg + 16.0f, reach ));
		}
		/* lined up first: a takeoff carrying speed across the line (a turn
		   just made at the point before) drifts the leap off it; c1a1c's
		   catwalk jump left at 221 with 156 a second across and fell 36
		   short, every run (K13 PC). Under 80 across, or 120 from the
		   landing whatever the speed, as before */
		float across_v = dxy > 1.0f ? fabsf( me->v.velocity[0] * ( to[1] - feet[1] ) - me->v.velocity[1] * ( to[0] - feet[0] )) / dxy : 0.0f;

		if( bot_fine > 0 && p->act == ACT_JUMP && now - bot.fine_jump_t >= 0.5 )
		{
			bot.fine_jump_t = now;
			Bot_Say( "rp-bot: jump %s point %d: %.0f across, takes off at %.0f, %.0f a second across, %s, pressed %.1f s on\n", bot.map,
				bot.at + 1, dxy, jump_at, across_v, ( me->v.flags & FL_ONGROUND ) ? "ground" : "air", bot.pressed_until - now );
		}
		/* a slide onto a ladder further than a walk off the lip carries the
		   user before the user falls under its foot: the user jumps off
		   the lip, as a player does, the air steering above bringing the
		   user onto it (c1a2b's first shaft ladder: walked off, the user
		   came down level with it, 7 short of touching it, every run; the
		   trace, K13 PC). One a walk-off reaches (c1a0a's, 517 down) is
		   walked off */
		if( p->act == ACT_SLIDE && bot.at + 1 < bot.n && bot.p[bot.at + 1].act == ACT_CLIMB && ( me->v.flags & FL_ONGROUND )
			&& now >= bot.pressed_until && dxy > 8.0f )
		{
			const botpoint_t *c = &bot.p[bot.at + 1];
			vec3_t            lad;
			float             h = feet[2] - c->z;

			if( h > 0.0f && Bot_LadderFoot( c, feet, lad, 1 ))
			{
				float lx = lad[0] - feet[0], ly = lad[1] - feet[1], ld = sqrtf( lx * lx + ly * ly );
				float range = 320.0f * sqrtf( 2.0f * h / 800.0f ) + 16.0f;

				if( ld > range && ld > 1.0f )
				{
					vec3_t  a0, a1;
					trace_t tr;

					a0[0] = me->v.origin[0] + 24.0f * lx / ld;
					a0[1] = me->v.origin[1] + 24.0f * ly / ld;
					a0[2] = me->v.origin[2] + 2.0f;
					VectorCopy( a0, a1 );
					a1[2] -= 42.0f;
					tr = SV_Move( a0, me->v.mins, me->v.maxs, a1, MOVE_NOMONSTERS, me, false );
					if( !tr.startsolid && tr.fraction >= 1.0f )
					{
						bot.pressed_until = now + 0.5;
						Bot_Say( "rp-bot: on %s the ladder past point %d is %.0f across, a walk off reaches %.0f: jumped off the lip\n",
							bot.map, bot.at + 1, ld, range );
						Cbuf_AddText( "+jump\nwait\n-jump\n" );
					}
				}
			}
		}
		/* a run-up first: standing within the takeoff (stopped at the lip for
		   a landing that comes and goes, or rounding something), a jump
		   from still carries the user nowhere; c1a3a's point 170, jumped
		   from still three times at 162, 141 and 119 across and fallen
		   each time (K13 PC pc23). The user backs off as a player does,
		   to the takeoff or 1.5 s at most, then runs at it (HL's ground
		   speed comes in a tenth of a second, so a short run-up is
		   enough) */
		float along_v = dxy > 1.0f ? ( me->v.velocity[0] * ( to[0] - feet[0] ) + me->v.velocity[1] * ( to[1] - feet[1] )) / dxy : 0.0f;

		/* (at the lip, too, when the landing is past the reach from it:
		   c1a3a's point 170, a platform that comes and goes, waited for
		   at the lip 225 across against a reach of 214, then walked off
		   from still; the trace, K13 PC) */
		int lip = p->act == ACT_JUMP && ( me->v.flags & FL_ONGROUND ) && dxy > 64.0f && dxy < jump_at + 48.0f && Bot_AtLip( me, feet, to );


		if( p->act == ACT_JUMP && ( me->v.flags & FL_ONGROUND ) && !bot.runup_t && dxy > 64.0f && ( dxy < jump_at - 24.0f || lip )
			&& along_v < 60.0f && now >= bot.pressed_until && bot.runup_at != bot.at + 1 )
		{
			bot.runup_t = now;
			bot.runup_at = bot.at + 1;
			bot.runup_d = dxy;
			Bot_Say( "rp-bot: on %s point %d's jump from still, %.0f across: backing off for a run-up\n", bot.map, bot.at + 1, dxy );
		}
		/* (backed off past the takeoff, 32 more: HL's ground speed builds in
		   about 16 units, and the takeoff waits for it; let jump at any
		   speed after a run-up, the user hopped on the spot at 30 a
		   second, c1a1d's point 17, the trace) */
		if( bot.runup_t && ( dxy >= Q_max( jump_at + 32.0f, bot.runup_d + 96.0f ) || now - bot.runup_t > 1.5 || now < bot.runup_t || p->act != ACT_JUMP ))
		{
			bot.runup_t = 0.0;
			Bot_Hold( "back", &bot.backing, 0 );
		}
		if( bot.runup_t )
		{
			Bot_Hold( "forward", &bot.forward, 0 );
			Bot_Hold( "back", &bot.backing, 1 );
			bot.best_t = now;
			return;
		}
		if( p->act == ACT_JUMP && ( dxy < jump_at || lip ) && ( across_v < 80.0f || dxy < 120.0f ) && ( along_v > 150.0f || dxy <= 64.0f )
			&& ( me->v.flags & FL_ONGROUND ) && now >= bot.pressed_until )
		{
			bot.pressed_until = now + 0.5;
			/* where and how the user took off: a jump that falls short
			   is told from one made late by this (K13: c1a1c's
			   catwalk) */
			Bot_Say( "rp-bot: on %s took off for point %d at %.0f across (from %.0f), %.0f a second along it, %.0f across it\n",
				bot.map, bot.at + 1, dxy, jump_at,
				( me->v.velocity[0] * ( to[0] - feet[0] ) + me->v.velocity[1] * ( to[1] - feet[1] )) / dxy,
				fabsf( me->v.velocity[0] * ( to[1] - feet[1] ) - me->v.velocity[1] * ( to[0] - feet[0] )) / dxy );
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
