"""Draws every file of the Takeo identity from one geometry.

Run: pip install cairosvg pillow fonttools && python3 assets/brand/generate.py
"""
import io, math, os, struct
import cairosvg
from PIL import Image
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
ROOT=os.path.abspath(os.path.join(os.path.dirname(__file__),"..",".."))
def rnd(pts,r):
    # rounded polygon
    n=len(pts); s=''
    for i in range(n):
        p0,p1,p2=pts[i-1],pts[i],pts[(i+1)%n]
        rr=r[i] if isinstance(r,list) else r
        def u(a,b):
            d=math.hypot(b[0]-a[0],b[1]-a[1]); return ((b[0]-a[0])/d,(b[1]-a[1])/d)
        a=u(p1,p0); b=u(p1,p2); ang=math.acos(max(-1,min(1,a[0]*b[0]+a[1]*b[1]))); t=rr/math.tan(ang/2)
        q0=(p1[0]+a[0]*t,p1[1]+a[1]*t); q1=(p1[0]+b[0]*t,p1[1]+b[1]*t)
        cr=a[0]*b[1]-a[1]*b[0]
        s+=f"{'M' if i==0 else 'L'}{q0[0]:.1f} {q0[1]:.1f}A{rr} {rr} 0 0 {0 if cr>0 else 1} {q1[0]:.1f} {q1[1]:.1f}"
    return s+'z'
INK,WHITE,CORAL='#171B45','#FFFFFF','#FF5A36'
# The mark on a 1000 grid: bar and stem are one piece, the right arm is the play triangle.
T=rnd([(60,120),(552,120),(552,880),(346,880),(346,362),(60,362)],[64,22,64,64,30,64])
A=rnd([(598,100),(950,287),(598,474)],[38,44,38])
G='<linearGradient id="c" x1="598" y1="100" x2="800" y2="474" gradientUnits="userSpaceOnUse"><stop stop-color="#FF8A5C"/><stop offset=".55" stop-color="#FF5A36"/><stop offset="1" stop-color="#E8412B"/></linearGradient>'
mark=lambda ink,arm: f'<path d="{T}" fill="{ink}"/><path d="{A}" fill="{arm}"/>'
def doc(w,h,body,defs=''): return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">'+(f'<defs>{defs}</defs>' if defs else '')+body+'</svg>\n'
font=instantiateVariableFont(TTFont(os.path.join(ROOT,'crates/takeo-render/fonts/Sora.ttf')),{'wght':700})
def text(s,x,base,size,fill,track=-0.03):
    gs,cm,k=font.getGlyphSet(),font.getBestCmap(),size/font['head'].unitsPerEm; d=''
    for ch in s:
        g=cm[ord(ch)]; p=SVGPathPen(gs,lambda v:f'{v:.1f}'.rstrip('0').rstrip('.')); gs[g].draw(TransformPen(p,(k,0,0,-k,x,base))); d+=p.getCommands(); x+=font['hmtx'][g][0]*k+track*size
    return f'<path d="{d}" fill="{fill}"/>',x
def horizontal(ink,arm,defs=''):
    t,x=text('Takeo',1130,850,980,ink); return doc(round(x+60),1000,mark(ink,arm)+t,defs)
def word(ink,arm,defs=''):
    # the letters tuck under the triangle
    t,x=text('akeo',606,874,660,ink,-0.03); return doc(round(x+60),1000,mark(ink,arm)+t,defs)
bg='<linearGradient id="b" x1="100" y1="100" x2="924" y2="924" gradientUnits="userSpaceOnUse"><stop stop-color="#2A3180"/><stop offset="1" stop-color="#0D1030"/></linearGradient>'
def icon(s=.6): return doc(1024,1024,f'<rect x="100" y="100" width="824" height="824" rx="186" fill="url(#b)"/><g transform="translate({512-505*s:.1f} {512-490*s:.1f}) scale({s})">{mark(WHITE,"url(#c)")}</g>',bg+G)
def png(svg,w): return Image.open(io.BytesIO(cairosvg.svg2png(bytestring=svg.encode(),output_width=w))).convert('RGBA')
S={'mark.svg':doc(1000,1000,mark(INK,'url(#c)'),G),'mark-on-dark.svg':doc(1000,1000,mark(WHITE,'url(#c)'),G),'mark-mono.svg':doc(1000,1000,mark('currentColor','currentColor')),
 'logo.svg':horizontal(INK,'url(#c)',G),'logo-on-dark.svg':horizontal(WHITE,'url(#c)',G),'wordmark.svg':word(INK,'url(#c)',G),'wordmark-on-dark.svg':word(WHITE,'url(#c)',G),'icon.svg':icon()}
if __name__=='__main__':
    here=os.path.join(ROOT,'assets','brand')
    for name,svg in S.items():
        open(os.path.join(ROOT,'assets','icon.svg') if name=='icon.svg' else os.path.join(here,name),'w').write(svg)
    for name in ('mark','mark-on-dark'): png(S[name+'.svg'],1024).save(os.path.join(here,name+'.png'),optimize=True)
    for name in ('logo','logo-on-dark','wordmark','wordmark-on-dark'): png(S[name+'.svg'],2000).save(os.path.join(here,name+'.png'),optimize=True)
    # Small sizes get a larger mark: at 16 px the gap to the triangle has to survive.
    def at(n): return png(icon(.6 if n>=64 else .72),n)
    at(1024).save(os.path.join(ROOT,'assets/icon.png'),optimize=True)
    at(256).save(os.path.join(ROOT,'assets/icon-256.png'),optimize=True)
    def raw(i): b=io.BytesIO(); i.save(b,'PNG',optimize=True); return b.getvalue()
    body=b''
    for tag,n in ((b'icp4',16),(b'icp5',32),(b'ic11',32),(b'ic12',64),(b'ic07',128),(b'ic08',256),(b'ic13',256),(b'ic09',512),(b'ic14',512),(b'ic10',1024)):
        d=raw(at(n)); body+=tag+struct.pack('>I',len(d)+8)+d
    open(os.path.join(ROOT,'packaging/macos/Takeo.icns'),'wb').write(b'icns'+struct.pack('>I',len(body)+8)+body)
    # Windows icons go to the edge; the margin is a macOS convention.
    def win(n):
        i=png(icon(.6 if n>=64 else .72),n*4).crop(tuple(round(v*n*4/1024) for v in (92,92,932,932)))
        return raw(i.resize((n,n),Image.LANCZOS))
    sizes=(16,20,24,32,40,48,64,128,256); datas=[win(n) for n in sizes]; off=6+16*len(sizes); head=struct.pack('<HHH',0,1,len(sizes))
    for n,d in zip(sizes,datas): head+=struct.pack('<BBBBHHII',n%256,n%256,0,0,1,32,len(d),off); off+=len(d)
    open(os.path.join(ROOT,'packaging/windows/takeo.ico'),'wb').write(head+b''.join(datas))
