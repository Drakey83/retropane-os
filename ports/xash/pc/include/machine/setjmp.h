/*
machine/setjmp.h - RetroPane OS: the PC build's jmp_buf (R620, cargo xtask
xash-pc), in front of picolibc's own.

picolibc's x86-64 buffer is 8 words, the System V registers. This build runs
in a Windows process (LegacySync's game player), whose ABI keeps ten
registers (rbx rbp rdi rsi r12-r15 rsp rip), the FPU's control words and
xmm6-xmm15 across a call: 32 words. setjmp and longjmp are face_pc.c's.
*/
#ifndef RP_PC_MACHINE_SETJMP_H
#define RP_PC_MACHINE_SETJMP_H

#define _JBTYPE long long
#define _JBLEN 32
typedef _JBTYPE jmp_buf[_JBLEN];

#endif
