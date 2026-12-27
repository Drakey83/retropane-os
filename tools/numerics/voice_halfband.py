"""The voice recorder's 2:1 halfband decimator (lib/voice, ADR-0032 S5),
designed offline: minimax by Lawson's iteratively reweighted least squares
over the passband (a halfband's stopband error mirrors its passband's).
Sweeps passband edges and tap counts, then prints the chosen filter's Q20
taps (8 kHz passband, 39 taps, 10 multiplies an output) and the quantized
response. Run: python -I tools/numerics/voice_halfband.py (numpy only).
"""
import numpy as np
fs=44100.0
def design(M, fp):
    wp=2*np.pi*fp/fs
    w=np.linspace(0,wp,2000)
    A=2*np.cos(np.outer(w,2*np.arange(1,M+1)-1))
    d=np.full(len(w),0.5)  # want H=1 -> 0.5+A a = 1
    wt=np.ones(len(w))
    for it in range(400):
        W=np.sqrt(wt)
        a,*_=np.linalg.lstsq(A*W[:,None],d*W,rcond=None)
        e=np.abs(A@a-d)
        wt=wt*e; wt/=wt.sum()
    return a, np.max(np.abs(A@a-d))
for fp in (8000,9000,9500):
    for M in (4,6,8,10,12):
        a,err=design(M,fp)
        print(fp, M, 4*M-1, "taps", "ripple/stop dB %.1f"%(20*np.log10(err)))
a,err=design(10,8000)
q=np.round(a*(1<<20)).astype(int)
print("Q20", list(q))
# quantized response
w=np.linspace(0,np.pi,20000)
H=0.5+2*np.cos(np.outer(w,2*np.arange(1,11)-1))@(q/(1<<20))
f=w*fs/2/np.pi
print("pass ripple dB %.4f"%(20*np.log10(np.max(np.abs(H[f<=8000]-1))+1e-30)))
print("stop dB %.1f"%(20*np.log10(np.max(np.abs(H[f>=fs/2-8000])))))
print("at 11025 %.3f"%H[np.argmin(abs(f-11025))])

# The textbook comparison: a 39-tap halfband windowed sinc (Hamming and
# Kaiser beta 6), cut at a quarter of the rate, measured over the same bands.
n = np.arange(-19, 20)
for name, win in (("hamming", np.hamming(39)), ("kaiser6", np.kaiser(39, 6.0))):
    h = 0.5 * np.sinc(n / 2.0) * win
    h /= h.sum()
    Hw = np.abs(np.exp(-1j * np.outer(w, n)) @ h)
    print(name, "pass dB %.1f" % (20 * np.log10(np.max(np.abs(Hw[f <= 8000] - 1)))),
          "stop dB %.1f" % (20 * np.log10(np.max(Hw[f >= fs / 2 - 8000]))))
