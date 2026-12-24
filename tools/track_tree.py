"""What a track model is made of: a quick reader, not the real one (that is to be Rust, in `assets`).

    python tools/track_tree.py                      the 25 tracks: nodes, meshes, triggers, how much is explained
    python tools/track_tree.py --png FILE MODEL...  tracks from above: seen, collided with (blue), spline (yellow), point 0 (red)

Reads `assets/` (made of the user's ROM). Its pictures are the game's: only into `dumps/`. Facts: NOTES.md, "Track models".
"""
import json,struct,collections,sys
R='assets/models/'
u32=lambda d,o:struct.unpack_from('>I',d,o)[0]
u16=lambda d,o:struct.unpack_from('>H',d,o)[0]
fl=lambda d,o,n:struct.unpack_from('>%df'%n,d,o)
def load(n):
    d=open(R+'%03d.bin'%n,'rb').read(); m=open(R+'%03d.mask'%n,'rb').read()
    rel={4*i for i in range(len(d)//4) if i//8<len(m) and m[i//8]>>(7-i%8)&1}
    return d,rel
def header(d):
    i=4;heads=[]
    while u32(d,i)!=0xffffffff: heads.append(u32(d,i)); i+=4
    i+=4; data=anim=altn=None
    while 1:
        s=d[i:i+4]; i+=4
        if s==b'HEnd':break
        if s==b'Data': n=u32(d,i); data=(i+4,n); i+=4+4*n
        elif s==b'Anim':
            anim=[]
            while u32(d,i): anim.append(u32(d,i)); i+=4
            i+=4
        elif s==b'AltN':
            while u32(d,i): i+=4
            i+=4
        else: raise Exception((s,hex(i)))
    return heads,data,anim,i
SZ={0x3064:0x3c,0x5064:0x1c,0x5065:0x20,0x5066:0x44,0xD064:0x4c,0xD065:0x58,0xD066:0x2c}
class T:
    def __init__(s,n):
        s.d,s.rel=load(n); s.cov=bytearray(len(s.d)); s.nodes={};s.meshes={};s.mats={};s.maps={};s.trig={};s.seen=collections.Counter();s.bad=collections.Counter()
        s.heads,s.data,s.anim,e=header(s.d); s.mark(0,e,1)
        for h in s.heads:
            if h: s.node(h)
    def mark(s,o,n,k):
        for i in range(o,min(o+n,len(s.d))): s.cov[i]=k
    def node(s,o,depth=0):
        s.seen[o]+=1
        if o in s.nodes or not o:return
        d=s.d;t=u32(d,o); 
        if t not in SZ: s.bad['node type %x'%t]+=1; return
        s.nodes[o]=t; s.mark(o,SZ[t],2)
        n=u32(d,o+0x14);c=u32(d,o+0x18); s.mark(c,4*n,2)
        for k in range(n):
            p=u32(d,c+4*k)
            if not p: continue
            if t==0x3064: s.mesh(p)
            else: s.node(p)
    def mesh(s,o):
        if o in s.meshes:return
        d=s.d;s.meshes[o]=1;s.mark(o,0x40,3)
        mat,mp=u32(d,o),u32(d,o+4)
        np,pt=struct.unpack_from('>HH',d,o+0x20)
        ln,un,cv,dl,vt=struct.unpack_from('>5I',d,o+0x24)
        nc,nv=struct.unpack_from('>HH',d,o+0x38)
        s.meshes[o]=dict(mat=mat,map=mp,np=np,pt=pt,ln=ln,un=un,cv=cv,dl=dl,vt=vt,nc=nc,nv=nv,tail=d[o+0x3c:o+0x40].hex())
        if ln: s.mark(ln,4*np,4)
        if cv: s.mark(cv,6*nc,5)
        if vt: s.mark(vt,16*nv,6)
        if dl:
            i=dl
            while d[i]!=0xDF: s.dlop=getattr(s,'dlop',collections.Counter()); s.dlop[d[i]]+=1; i+=8
            s.mark(dl,i+8-dl,7)
        if mat: s.mats[mat]=1
        if mp: s.mapping(mp)
    def mapping(s,o):
        if o in s.maps:return
        d=s.d; s.maps[o]=1; s.mark(o,0x40,8)
        p=u32(d,o+0x3c); 
        while p and p not in s.trig and p<len(d):
            s.trig[p]=u16(d,p+0x24); s.mark(p,0x2c,9); p=u32(d,p+0x28)
def tris_col(d,m):
    P=[struct.unpack_from('>3h',d,m['cv']+6*k) for k in range(m['nc'])]; out=[];at=0
    for k in range(m['np']):
        n={3:3,4:4}.get(m['pt']) or u32(d,m['ln']+4*k)
        q=P[at:at+n]; at+=n
        if m['pt']==5: out+=[(q[i],q[i+1],q[i+2]) for i in range(len(q)-2)]
        elif m['pt']==4: out+=[(q[0],q[1],q[2]),(q[0],q[2],q[3])]
        else: out.append(tuple(q))
    return out,at==m['nc']
def tris_vis(d,m):
    V=[struct.unpack_from('>3hH2h4B',d,m['vt']+16*k) for k in range(m['nv'])]; buf=[None]*64; out=[]; i=m['dl'];bad=0
    while d[i]!=0xDF:
        o=d[i]
        if o==1:
            n=(u16(d,i+1)>>4)&0xff; end=d[i+3]>>1; a=(u32(d,i+4)-m['vt'])//16
            for k in range(n):
                if 0<=a+k<len(V): buf[end-n+k]=V[a+k]
                else: bad+=1
        elif o in(5,6):
            for b in ((1,) if o==5 else (1,5)):
                t=[buf[d[i+b+k]//2] for k in range(3)]
                if None in t: bad+=1
                else: out.append(t)
        i+=8
    return out,bad
def under(t):
    s=set()
    def go(o,inside):
        if o not in t.nodes: return
        ty=t.nodes[o]; inside|=ty>=0xD064
        for k in range(u32(t.d,o+0x14)):
            p=u32(t.d,u32(t.d,o+0x18)+4*k)
            if ty==0x3064:
                if inside: s.add(p)
            elif p: go(p,inside)
    for h in t.heads: go(h,False)
    return s


def explained(t):
    for m in t.mats:
        t.mark(m, 0x10, 10)
        for at, n in ((8, 0x40), (0xC, 0x34)):
            if u32(t.d, m + at): t.mark(u32(t.d, m + at), n, 10)
    for a in t.anim or []: t.mark(a, 0x124, 11)
    return 100 * (1 - sum(1 for c, b in zip(t.cov, t.d) if not c and b) / len(t.d))


def table(tracks):
    for tr in tracks:
        t = T(tr['model'])
        M = list(t.meshes.values())
        print('%3d %-28s %6d bytes %3d nodes %3d meshes (%3d seen, %3d solid) %5d vertices, %d materials, %d surfaces, triggers %s, explained %.1f%%, bad %s' % (
            tr['model'], tr['name'].strip('~'), len(t.d), len(t.nodes), len(M), sum(m['vt'] != 0 for m in M), sum(m['cv'] != 0 for m in M),
            sum(m['nv'] for m in M if m['vt']), len(t.mats), len(t.maps), dict(collections.Counter(t.trig.values())), explained(t), dict(t.bad)))


def pictures(tracks, file, models):
    from PIL import Image, ImageDraw
    tr = {x['model']: x for x in tracks}
    S=900; im=Image.new('RGB',(S*len(models),S),(24,26,32)); dr=ImageDraw.Draw(im)
    for col,n in enumerate(models):
        t=T(n);d=t.d;mv=under(t)
        vis=[];cols=[];ok=0;bad=0
        for o,m in t.meshes.items():
            if o in mv: continue
            if m['vt'] and m['dl']:
                a,b=tris_vis(d,m); vis+=a; bad+=b
            if m['cv']:
                a,g=tris_col(d,m); cols+=a; ok+=g
        sp=json.load(open('assets/splines/%02d.json'%tr[n]['spline']))['points']
        xs=[p['position'][0] for p in sp];ys=[p['position'][1] for p in sp]
        x0,x1,y0,y1=min(xs)-900,max(xs)+900,min(ys)-900,max(ys)+900; k=min(S/(x1-x0),S/(y1-y0))
        f=lambda p:(col*S+(p[0]-x0)*k,S-(p[1]-y0)*k)
        box=lambda t:all(x0<=p[0]<=x1 and y0<=p[1]<=y1 for p in t)
        for q in sorted((q for q in vis if box(q)),key=lambda q:max(v[2] for v in q)):
            c=tuple(sum(v[6+j] for v in q)//3 for j in range(3)); dr.polygon([f(v) for v in q],fill=c)
        for q in cols:
            if box(q): dr.line([f(q[0]),f(q[1]),f(q[2]),f(q[0])],fill=(70,150,190))
        for i,p in enumerate(sp):
            for j in p['next']: dr.line([f(p['position']),f(sp[j]['position'])],fill=(255,210,60),width=4)
        a=f(sp[0]['position']); dr.ellipse([a[0]-9,a[1]-9,a[0]+9,a[1]+9],fill=(255,60,60))
        print(n,tr[n]['name'],'visible tris',len(vis),'bad',bad,'collision tris',len(cols),'counts ok',ok,'of',sum(1 for o,m in t.meshes.items() if m['cv'] and o not in mv),'meshes under transforms',len(mv),'head0==head1',t.heads[0]==t.heads[1])
    im.save(file)


if __name__ == '__main__':
    tracks = json.load(open('assets/tracks.json'))
    if sys.argv[1:2] == ['--png']: pictures(tracks, sys.argv[2], [int(a) for a in sys.argv[3:]])
    else: table(tracks)
