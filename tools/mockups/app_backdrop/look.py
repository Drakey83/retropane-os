def curve(i):
    x=i/255
    y=0.5*(2*x)**1.75 if x<0.5 else 1-0.5*(2*(1-x))**1.75
    return round(255*y)
def theme(c):
    r,g,b=(c>>16)&255,(c>>8)&255,c&255
    y=(77*r+150*g+29*b)>>8
    def sat(v):
        d=(v-y)*30; s=y+int(d/25)  # Rust truncates toward zero
        return max(0,min(255,s))
    return 0xFF000000|curve(sat(r))<<16|curve(sat(g))<<8|curve(sat(b))
