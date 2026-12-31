"""Rebuild the Windows and egui icons with Pillow from the project root."""
import math as m
import random
from PIL import Image, ImageDraw, ImageColor

random.seed(84)
S=4
W,H=316,562
im=Image.new("RGB",(W*S,H*S))
d=ImageDraw.Draw(im)
def pts(a):return [(round(x*S),round(y*S)) for x,y in a]
def poly(c,*a):d.polygon(pts(a),fill=c)
def line(c,a,w=1):d.line(pts(a),fill=c,width=round(w*S),joint='curve')
def oval(c,x,y,rx,ry):d.ellipse(pts([(x-rx,y-ry),(x+rx,y+ry)]),fill=c)
def mix(a,b,t):
    t=max(0,min(1,t))
    return tuple(round(i+(j-i)*t) for i,j in zip(ImageColor.getrgb(a),ImageColor.getrgb(b)))
for i in range(H*S):
    y=i/S
    c=mix('#1b1719','#462321',(y-42)/150) if y<192 else mix('#462321','#fa6934',(y-192)/137)
    d.line([(0,i),(W*S,i)],c)
glow=Image.new('L',im.size)
g=ImageDraw.Draw(glow)
for i in range(240*S,0,-1):
    g.ellipse([158*S-i,282*S-i,158*S+i,282*S+i],round(220*(1-i/960)**2))
im.paste('#ff6326',mask=glow)
for i in range(107):
    x=random.randrange(W);y=random.randrange(9,280)
    if 18<x<290 and 25<y<94:continue
    r=random.choice([.35,.45,.6,.8])
    oval(random.choice(['#f39455','#91513d','#faca97']),x,y,r,r)
for x,y,s in [(63,148,3),(247,99,2.5),(189,169,2),(22,203,2),(288,181,3),(127,114,1.8)]:
    poly('#ffd19c',(x,y-s*1.6),(x+.6,y-.5),(x+s,y),(x+.6,y+.5),(x,y+s*1.6),(x-.6,y+.5),(x-s,y),(x-.6,y-.5))
for x,y,w in [(271,131,53),(142,151,31),(49,183,25)]:
    line('#974333',[(x,y),(x-w,y+w*.42)],.5)
    line('#ffaf69',[(x-w*.72,y+w*.42*.72),(x-w,y+w*.42)],.7)
for r in [102,108,137]:
    d.arc(pts([(158-r,289-r),(158+r,289+r)]),180,360,fill='#ac5133' if r!=108 else '#86402e',width=2)
for i in range(-88,89):
    y=289+i
    w=m.sqrt(88**2-i**2)
    line(mix('#ffde93','#ff6933',(i+88)/146),[(158-w,y),(158+w,y)],1.25)
for x,y,w in [(0,218,87),(247,233,80),(180,248,144),(0,241,61),(7,270,121),(16,278,96),(247,199,70)]:
    col=mix('#78312a','#ff8341',(y-196)/82)
    poly(col,(x,y),(x+w*.31,y-2),(x+w*.45,y-1),(x+w*.71,y-5),(x+w*.8,y-2),(x+w,y),(x+w*.32,y+1))
    line(col,[(x+w*.29,y+4),(x+w*.86,y+4)],.6)
def ridge(base,c,lit):
    a=[]
    for (x,y),(u,v) in zip(base,base[1:]):
        a.extend([(i,y+(v-y)*(i-x)/(u-x)+random.uniform(-1.5,1.5)) for i in range(x,u,2)])
    poly(c,*a,(W,H),(0,H))
    for i,(x,y) in enumerate(base[1:-1],1):
        if y>=base[i-1][1] or y>=base[i+1][1]:continue
        sign=1 if x<158 else -1
        u,v=base[i+sign]
        poly(lit,(x,y),(u,v),(x+sign*9,y+19),(x+sign*14,y+35),(x+sign*2,y+14),(x-sign*4,y+19))
        for j in range(5):
            dx=random.randint(0,9)*sign
            line(lit,[(x+dx,y+abs(dx)*1.3+2),(x+dx*2-sign*8,y+random.randint(20,32))],.75)
ridge([(0,270),(23,256),(63,301),(90,281),(124,307),(169,288),(198,305),(232,273),(248,282),(278,249),(318,275)],'#a33e28','#ec6630')
ridge([(0,285),(43,310),(65,292),(112,339),(147,329),(182,350),(218,310),(234,318),(278,287),(296,292),(318,268)],'#6a2921','#bb4828')
def pine(x,y,h,c):
    line(c,[(x,y-h),(x,y)],max(.7,h*.024))
    for j in range(2,20):
        w=h*j/108
        yy=y-h+h*j/22
        for s in [-1,1]:
            poly(c,(x,yy-h*.14),(x+s*w*random.uniform(.58,1.12),yy+h*.035),(x+s*w*.42,yy),(x+s*w*.56,yy+h*.06),(x,yy))
for off,col in [(0,'#482120'),(28,'#2b191a'),(61,'#1c1517')]:
    for x in range(-5,W+6,3):
        y=310+off+92*m.sin(m.pi*x/W)+random.uniform(-6,6)
        line(col,[(x,y),(x,H)],4)
        pine(x,y+3,random.randint(12,46),col)
for x,y,h in [(17,413,136),(33,404,76),(295,419,109),(312,421,157),(59,450,93),(265,455,65)]:pine(x,y,h,'#191416')
poly('#151315',(0,457),(67,429),(100,397),(125,392),(177,390),(227,397),(240,410),(234,414),(249,438),(316,464),(316,562),(0,562))
poly('#7d3021',(58,437),(101,396),(138,391),(206,391),(226,396),(235,404),(205,400),(172,404),(128,399),(100,405))
poly('#40201b',(98,410),(137,401),(193,405),(156,407),(125,418),(128,412))
poly('#4a251f',(197,405),(227,400),(239,410),(227,407),(230,420),(217,408))
for i in range(84):
    x=random.randrange(W);y=random.randrange(310,498)
    if 61<x<255 and y<417:continue
    line(random.choice(['#da5526','#683127','#f99d52']),[(x,y),(x+random.random(),y-1.6)],.8)
ink='#1c1416'
for x in [127,146,176,191]:
    line(ink,[(x,319),(x+(x-158)*.29,394)],4)
for y in [323,358]:
    a=(y-323)*.12
    for x,u in [(127-a,146-a*.45),(146-a*.45,176+a*.5),(176+a*.5,191+a)]:
        line(ink,[(x,y),(u+3,y+35)],2)
        line(ink,[(u,y),(x-3,y+35)],2)
    line(ink,[(120-a,y),(198+a,y)],3)
line(ink,[(110,321),(206,321)],5)
line(ink,[(110,309),(206,309)],1.5)
for x in range(111,207,6):line(ink,[(x,309),(x,321)],1)
poly(ink,(124,288),(189,288),(189,321),(124,321))
poly(ink,(115,290),(151,276),(176,278),(200,290))
for x in range(127,187,10):
    poly('#ffb256' if x>147 else '#a64627',(x,292),(x+8,292),(x+8,304),(x,304))
    line('#ffdd86' if x>147 else '#e9632d',[(x,303),(x+7,303)],2)
for x,h in [(140,251),(173,222),(182,261)]:
    line(ink,[(x,286),(x,h)],1.5)
    line(ink,[(x-4,h+10),(x+4,h+10)],1)
    line(ink,[(x-4,h+16),(x+4,h+16)],1)
line(ink,[(165,282),(173,237),(180,282)],1)
oval('#e44521',173,222,2,2)
oval('#fffad9',173,222,1,1)
for x,y,h in [(89,420,74),(107,407,54),(227,419,69),(251,443,120),(66,422,105)]:pine(x,y,h,'#171315')
for i in range(75):
    x=random.randrange(100,222);y=random.randrange(392,400)
    line('#e4652f',[(x,y),(x+random.randrange(1,6),y)],.5)
# Extend the ridge to a panoramic header and fade it under the title and controls.
banner=Image.new("RGB",(896,216),"#1c181a")
scene=im.crop((0,179*S,W*S,435*S)).resize((316,256),Image.Resampling.LANCZOS)
banner.paste(scene,(456,0))
banner.paste(scene.crop((0,0,66,256)).transpose(Image.Transpose.FLIP_LEFT_RIGHT).resize((160,256)),(296,0))
banner.paste(scene.crop((254,0,316,256)).transpose(Image.Transpose.FLIP_LEFT_RIGHT).resize((124,256)),(772,0))
mask=Image.new('L',banner.size)
for x in range(banner.width):
    a=min(max((x-306)/218,0),1,max(0,(912-x)/192))
    for y in range(banner.height):
        shadow=1-min(1,max(0,(x-692)/50))*max(0,1-y/110)
        mask.putpixel((x,y),int(255*a*a*(3-2*a)*shadow))
banner=Image.composite(banner,Image.new("RGB",banner.size,"#1c181a"),mask)

# Align the windows, antenna and deck to whole pixels for each Windows icon size.
# Keep sloping edges antialiased but don't blur adjacent one-pixel details.
small_grid = {
    # roof apex / eaves, window top / bottom, deck top / bottom, cabin inset, pillar
    16: (3,6,6,8,9,10,3,1),
    20: (4,7,7,10,11,12,4,1),
    24: (5,9,9,12,13,15,4,2),
    28: (6,10,10,14,15,17,5,2),
    32: (7,11,11,16,17,19,6,2),
    36: (8,13,13,18,19,22,6,2),
    40: (9,14,14,20,21,24,7,2),
    48: (10,17,17,24,25,28,8,3),
}
def small_tower(n):
    k=12
    apex,eaves,top,bottom,deck,base,inset,post=small_grid[n]
    high=Image.new('RGBA',(n*k,n*k))
    canvas=ImageDraw.Draw(high)
    dark='#1c1012'
    def points(*coords):
        return [(round(x*k),round(y*k)) for x,y in coords]
    def box(col,l,t,r,b):
        canvas.rectangle((l*k,t*k,r*k-1,b*k-1),fill=col)
    def shape(col,*coords):
        canvas.polygon(points(*coords),fill=col)
    for i in range(n*k):
        c=mix('#ffbe52','#ff531c',(i/(n*k))**1.25)
        canvas.line([(0,i),(n*k,i)],fill=c)
    # A single backlit cabin, readable even at 16 px.
    mid=n//2
    mast=mid+round(n*.08)
    box(dark,mast,round(n*.065),mast+post,apex+2*post)
    if n>=28:
        box(dark,mast-post,round(n*.12),mast+2*post,round(n*.12)+1)
    shape(dark,(round(n*.06),eaves),(mid,apex),(n-round(n*.06),eaves))
    box(dark,inset,eaves-1,n-inset,deck)
    box(dark,inset-post,deck,n-inset+post,base)
    window=(n-2*inset-4*post)//3
    for l,r in [(inset+post,inset+post+window),
                (inset+2*post+window,n-inset-2*post-window),
                (n-inset-post-window,n-inset-post)]:
        box('#fff3bc',l,top,r,bottom)
    for side in [0,1]:
        def x(v): return n-v if side else v
        leg=round(n*.25)
        width=n*.093
        shape(dark,(x(leg),base),(x(leg+width),base),
              (x(leg+width-n*.064),n),(x(leg-n*.064),n))
        canvas.line(points((x(leg+width*.4),base-.5),(x(n-leg),n*.94)),
                    fill=dark,width=round(k*n*.073))
    shape(dark,(0,n),(0,n*.94),(mid,n*.847),(n,n*.94),(n,n))
    mask=Image.new('L',high.size)
    ImageDraw.Draw(mask).rounded_rectangle((0,0,n*k-1,n*k-1),radius=round(n*k*.24),fill=255)
    high.putalpha(mask)
    return high.resize((n,n),Image.Resampling.BOX)

def tower(size):
    if size in small_grid:
        return small_tower(size)
    global S,d
    S=6
    art=Image.new("RGBA",(256*S,256*S))
    d=ImageDraw.Draw(art)
    dark="#21161a"
    for y in range(256):
        line(mix('#ffbe60','#f05323',y/218),[(0,y),(256,y)],1.5)
    oval('#ffdc83',128,128,95,95)
    poly('#ea5727',(0,180),(44,146),(86,180),(165,163),(214,122),(256,161),(256,256),(0,256))
    for x,y,h in [(25,239,75),(47,238,49),(229,231,80),(209,236,48)]:pine(x,y,h,'#702720')
    poly(dark,(0,227),(85,206),(180,206),(256,226),(256,256),(0,256))
    for x,u in [(87,68),(169,188)]:
        line(dark,[(x,133),(u,222)],15)
        line(dark,[(x,137),(256-u,221)],11)
    line(dark,[(149,30),(149,90)],8)
    line(dark,[(132,48),(167,48)],6)
    line(dark,[(103,58),(103,85)],5)
    oval('#c9381b',149,27,6,6)
    oval('#fff1bd',149,27,3,3)
    poly(dark,(38,94),(128,64),(218,94),(190,94),(190,137),(66,137),(66,94))
    line(dark,[(44,136),(212,136)],14)
    for i in range(4):
        x=78+i*26
        w=20
        poly('#ffe191',(x,97),(x+w,97),(x+w,120),(x,120))
    mask=Image.new('L',art.size)
    ImageDraw.Draw(mask).rounded_rectangle((4*S,4*S,252*S,252*S),radius=56*S,fill=255)
    art.putalpha(mask)
    return art.resize((size,size),Image.Resampling.LANCZOS)
sizes=[*small_grid,64,96,128,256]
tower(256).save('src/tower.ico',sizes=[(n,n) for n in sizes],append_images=[tower(n) for n in sizes[:-1]])
tower(32).save("src/tower.png")
