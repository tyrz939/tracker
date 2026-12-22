"""Build local Orchestra 2 assets. Run from the repository root with Python 3.13, NumPy and SciPy.

Each recording is resampled, tuned, levelled against its neighbours and given a loop that keeps its
natural ending: `tail` in the manifest is the frame where the player lets go."""
from pathlib import Path
import numpy as np
from scipy import signal
import hashlib, json, math, os, re, struct, time, wave, zipfile, io
from concurrent.futures import ThreadPoolExecutor, ProcessPoolExecutor
from urllib.request import Request, urlopen
from urllib.parse import quote

CACHE = Path('target/bake')
OUT = Path('samples/orch2')
SOURCES = [('sgossner/VSCO-2-CE','440300901dfe9275fd84e0b7763af1f8443ae62e'),
           ('chombium/Sonatina-Symphonic-Orchestra','64a66eda18c5cc1039a56c902d0555df56742300')]
GROUPS = {
 'Strings/Violin Section': 'violins', 'Strings/Viola Section': 'violas',
 'Strings/Cello Section': 'celli', 'Strings/Solo Contrabass':'basses',
 'Brass/F Horn':'horns', 'Brass/Tenor Trombone':'trombones',
 'Brass/Trumpet':'trumpets', 'Brass/Tuba':'tuba',
 'Woodwinds/Flute':'flute','Woodwinds/Clarinet':'clarinet',
 'Woodwinds/Bassoon':'bassoon','Woodwinds/Oboe':'oboe',
 'Strings/Solo Violin':'violin_solo',
 'Strings/Harp':'harp','Percussion/Glock':'glock','Percussion/Timpani':'timpani',
 'VSCO 1 Percussion/drums/bass/bdrum_': 'gran_cassa',
 'VSCO 1 Percussion/varMetal/Cymbals':'cymbals',
 'Sonatina Symphonic Orchestra/Samples-looped/Chorus':'choir',
 'Sonatina Symphonic Orchestra/Samples/Percussion/chimes-':'bells'
}

def inventory():
    CACHE.mkdir(parents=True,exist_ok=True)
    for i,(repo,rev) in enumerate(SOURCES):
        tree = CACHE/f'{i}.json'
        if not tree.exists():
            tree.write_bytes(urlopen(f'https://api.github.com/repos/{repo}/git/trees/{rev}?recursive=1').read())
        source = json.loads(tree.read_bytes())
        if source['sha'] != rev or source.get('truncated'):
            raise ValueError(f'Incomplete or stale tree at {tree}')
        for x in source['tree']:
            p = x['path']
            if not p.endswith('.wav'): continue
            for prefix,name in GROUPS.items():
                if not p.startswith(prefix): continue
                part = p[len(prefix):].strip('/').partition('/')[0].lower()
                if part in ('expvib','harmonm-sus'): continue
                if name=='cymbals' and 'clash' not in p and 'softmall_roll' not in p: continue
                if name=='gran_cassa' and not re.match('[fmp]+_',part): continue
                yield name,part,p,x['sha'],f'https://raw.githubusercontent.com/{repo}/{rev}/{quote(p)}'

def fetch(item):
    name,part,p,sha,url=item
    dest=CACHE/(sha+'.wav')
    for attempt in range(5):
        try:
            data=dest.read_bytes() if dest.exists() else urlopen(url,timeout=60).read()
            if hashlib.sha1(f'blob {len(data)}\0'.encode()+data).hexdigest()!=sha:
                dest.unlink(missing_ok=True)
                raise ValueError('bad Git blob '+p)
            if not dest.exists(): dest.write_bytes(data)
            return
        except Exception:
            if attempt==4: raise
            time.sleep(2**attempt)

def download():
    items=list(inventory())
    print(len(items),'sources',flush=True)
    with ThreadPoolExecutor(12) as pool:
        for i,_ in enumerate(pool.map(fetch,items)):
            if i%50==0: print(i,flush=True)


class RemoteZip(io.RawIOBase):
    url='https://zenodo.org/records/2641166/files/360-BRIR-FOAIR-database.zip'
    size=6554953572
    pos=0
    def seek(self,n,whence=0):
        self.pos=[0,self.pos,self.size][whence]+n
        return self.pos
    def tell(self): return self.pos
    def read(self,n=-1):
        end=self.size if n<0 else min(self.size,self.pos+n)
        if end<=self.pos: return b''
        if end-self.pos>8000000: raise ValueError('unexpected range')
        with urlopen(Request(self.url,headers={'Range':f'bytes={self.pos}-{end-1}'}),timeout=60) as r:
            if r.status!=206 or not r.headers['Content-Range'].startswith(f'bytes {self.pos}-'):
                raise ValueError('server ignored Range')
            self.pos=end
            return r.read()

def save(path,channels):
    path.parent.mkdir(parents=True,exist_ok=True)
    x=np.array(channels).T
    pcm=np.round(x*(30000/max(np.abs(x).max(),1e-10))).astype('<i2')
    with wave.open(str(path),'wb') as w:
        w.setparams((x.shape[1],2,48000,0,'NONE','NONE'))
        w.writeframes(pcm.tobytes())

def hall():
    path=CACHE/'C6m.wav'
    if not path.exists():
        with zipfile.ZipFile(RemoteZip()) as z:
            path.write_bytes(z.read('360-BRIR-FOAIR-database/FOA/B Format (AmbiX)/C6m.wav'))
    data=path.read_bytes()
    if hashlib.sha256(data).hexdigest()!='e61c6410281ab81699908e50474187960f99e76385062d41f1642c859374f7c9':
        raise ValueError('IR hash mismatch')
    off=data.index(b'data')+4
    frames=list(struct.iter_unpack('<4f',data[off+4:off+4+struct.unpack_from('<I',data,off)[0]]))
    direct=max(range(len(frames)),key=lambda i:abs(frames[i][0]))
    tail=frames[direct+192:]
    channels=[]
    for side in (1,-1):
        dc=0
        out=[]
        for i,(w,y,z,x) in enumerate(tail):
            v=w+(x+side*y)/math.sqrt(2)
            dc+=.002*(v-dc)
            out.append((v-dc)*min(1,i/480,(len(tail)-i)/24000))
        channels.append(out)
    save(OUT/'ir/huddersfield_c6m.wav',channels)


# Mean loudness (K weighted dB) and slope (dB per semitone) each patch is levelled to, around a centre key.
# These are the averages and half the slopes of the first pack, whose neighbouring zones differed by up to 11 dB.
LEVELS = {
    'basses': dict(pizz=(-11.1, 0.06, 39), spic=(-10.6, 0.07, 39), sus=(-17.0, 0.05, 43), trem=(-16.8, 0.01, 43)),
    'bassoon': dict(stac=(-11.9, -0.02, 54), sus=(-18.4, 0.01, 54)),
    'bells': dict(sus=(-9.6, 0.13, 66)),
    'celli': dict(pizz=(-8.5, -0.01, 57), spic=(-8.4, 0.02, 57), sus=(-14.6, 0.0, 56), trem=(-17.7, 0.05, 58)),
    'choir': dict(sus=(-17.0, 0.06, 76)),
    'choir_men': dict(sus=(-20.2, 0.03, 54)),
    'clarinet': dict(stac=(-8.1, 0.04, 69), sus=(-17.9, 0.0, 70)),
    'cymbals': dict(roll=(-7.7, 0.0, 60), sus=(-9.1, 0.0, 60)),
    'flute': dict(stac=(-6.9, 0.06, 81), sus=(-16.7, 0.04, 77)),
    'glock': dict(sus=(-7.5, -0.08, 94)),
    'gran_cassa': dict(sus=(-10.5, 0.0, 60)),
    'harp': dict(sus=(-11.8, 0.07, 65)),
    'horns': dict(mute=(-19.1, -0.01, 61), stac=(-9.6, 0.03, 54), sus=(-19.7, 0.0, 50)),
    'oboe': dict(stac=(-8.5, 0.0, 73), sus=(-15.7, 0.02, 74)),
    'timpani': dict(roll=(-15.5, -0.05, 49), sus=(-10.3, 0.03, 49)),
    'trombones': dict(stac=(-10.4, 0.08, 51), sus=(-15.8, 0.05, 51)),
    'trumpets': dict(mute=(-16.3, 0.0, 69), stac=(-7.5, 0.03, 68), sus=(-18.3, 0.0, 69)),
    'tuba': dict(stac=(-9.3, 0.0, 48), sus=(-18.1, -0.01, 46)),
    'violas': dict(pizz=(-9.4, 0.02, 66), spic=(-8.0, 0.02, 67), sus=(-15.7, 0.02, 66), trem=(-16.0, 0.01, 67)),
    'violin_solo': dict(pizz=(-9.2, 0.0, 76), spic=(-8.7, 0.0, 76), sus=(-14.4, 0.0, 76), trem=(-16.4, 0.0, 76)),
    'violins': dict(pizz=(-9.2, 0.01, 69), spic=(-8.7, 0.07, 69), sus=(-12.4, 0.01, 69), trem=(-16.4, 0.06, 70)),
}
# Fade when a note has no recorded ending, and how a hand damps a ringing instrument.
RELEASE = dict(violins=420, violas=420, celli=460, basses=520, violin_solo=300, choir=650, choir_men=700,
               harp=520, timpani=480, gran_cassa=700, cymbals=900, glock=1100, bells=1500)
RING = ('harp', 'bells', 'glock', 'gran_cassa', 'cymbals', 'timpani')
# The five drums, low to high, by the principal mode of each recording. A roll wanders around its pitch.
TIMPANI = dict(sus=(41.46, 46.79, 49.49, 52.43, 54.57), roll=(41.95, 47.45, 49.45, 52.45, 54.95))
# A bell's partials are not harmonic. Its strike note already agrees with its label.
UNTUNED = ('bells', 'gran_cassa', 'cymbals', 'timpani')
RATE = 48000


def mapping(item):
    name,part,p,h,_=item
    art={'pizzt':'pizz','stacc':'stac','straightm-sus':'mute','rolls':'roll','susp':'roll'}.get(part,part)
    if name in ('flute','oboe','bassoon','trumpets','trombones') and part in ('vib','susvib'): art='vib'
    elif art not in ('spic','pizz','trem','stac','mute','roll'): art='sus'
    if name=='choir' and '-male-' in p: name='choir_men'
    # The digit in a timpani file name is a drum, not an octave.
    if name=='timpani': root=round(TIMPANI[art][int(p.split('Timpani')[-1][0])-1])
    elif name in ('gran_cassa','cymbals'): root=60
    else:
        # VSCO's pitched directories use C3 for middle C, except the harp and the solo violin's long
        # and plucked notes. Sonatina uses scientific pitch notation.
        note,octave=re.search(r'[_-]([a-g]#?)(\d)',p.split('/')[-1],re.I).groups()
        scientific=name in ('harp','bells','choir','choir_men') or name=='violin_solo' and art in ('sus','pizz')
        root=12*(int(octave)+(1 if scientific else 2))+'C C# D D# E F F# G G# A A# B'.split().index(note.upper())
    v=re.search(r'_v(\d)',p)
    dyn=v[1] if v else '1'
    if name=='violin_solo' and not v: dyn='2' if '_f' in p.split('/')[-1][12:] else '1'
    if name in ('gran_cassa','cymbals'):
        mark=re.search(r'_(ppp|pp|p|mp|mf|fff|ff|f)_',p)
        dyn='ppp pp p mp mf f ff fff'.split().index(mark[1])+1 if mark else 5
    mode='ring' if name in RING else 'oneshot' if art in ('stac','spic','pizz') else 'loop'
    return name,art,root,int(dyn),mode


def source(path):
    with wave.open(str(path)) as w:
        n,count,rate=w.getsampwidth(),w.getnchannels(),w.getframerate()
        raw=w.readframes(w.getnframes())
    if n==2: x=np.frombuffer(raw,'<i2')/32768
    elif n==3:
        b=np.frombuffer(raw,np.uint8).reshape(-1,3).astype(np.int32)
        x=(b[:,0]<<8|b[:,1]<<16|b[:,2]<<24)/2**31
    else: raise ValueError(path)
    x=x.reshape(-1,count)
    if rate!=RATE:
        g=math.gcd(rate,RATE)
        x=signal.resample_poly(x,RATE//g,rate//g,axis=0)
    return x


def loudness(x):
    """K weighted power of each frame, both channels averaged."""
    y=signal.lfilter([1.53512485958697,-2.69169618940638,1.19839281085285],[1,-1.69065929318241,.73248077421585],x,axis=0)
    y=signal.lfilter([1,-2,1],[1,-1.99004745483398,.99007225036621],y,axis=0)
    return (y*y).mean(1)


def smooth(p,n):
    n=max(3,int(n)|1)
    w=np.hanning(n+2)[1:-1]
    top=signal.fftconvolve(p,w/w.sum(),'same')
    return np.maximum(top/signal.fftconvolve(np.ones(len(p)),w/w.sum(),'same'),1e-14)


def spectral_pitch(m,hz,count):
    """Cents from hz to the note, from the energy centre of each partial."""
    n=1<<19
    s=np.abs(np.fft.rfft(m[:n]*np.hanning(min(n,len(m))),n))
    step=RATE/n
    partials=[k for k in range(1,count+1) if hz*k<10000]
    dev=np.arange(-140,141)
    score=sum(np.interp(hz*k*2**(dev/1200)/step,np.arange(len(s)),s) for k in partials)
    guess=dev[score.argmax()]
    found=[]
    for k in partials:
        lo,hi=(int(hz*k*2**((guess+d)/1200)/step) for d in (-32,32))
        w=s[lo:hi+2]**2
        if len(w)>4: found.append((1200*math.log2(np.average(np.arange(lo,lo+len(w)),weights=w)*step/(hz*k)),math.sqrt(w.sum())))
    found.sort()
    total=np.cumsum([w for _,w in found])
    return found[int(np.searchsorted(total,total[-1]/2))][0]


def lag_pitch(m,hz):
    """The same, from the autocorrelation peak several periods out."""
    m=m[:RATE*2]
    n=1<<int(math.ceil(math.log2(2*len(m))))
    r=np.fft.irfft(np.abs(np.fft.rfft(m,n))**2)[:len(m)]
    r=r/np.maximum(np.arange(len(m),0,-1),1)
    best=None
    for periods in (1,2,4,8):
        lag=RATE/hz*periods
        if best is not None: lag*=2**(-best/1200)
        if lag*3>len(m): break
        span=140 if best is None else 60/periods
        a,b=int(lag*2**(-span/1200)),int(lag*2**(span/1200))+2
        i=a+int(r[a:b].argmax())
        if not 0<i<len(r)-1: break
        d=r[i-1]-2*r[i]+r[i+1]
        i+=.5*(r[i-1]-r[i+1])/d if d else 0
        best=1200*math.log2(RATE*periods/hz/i)
    return best


def tuning(name,art,m,root):
    """Correction in cents. Two methods must agree on it. If they agree only that a loose recording (a
    tremolo, a breathy staccato) is clearly off one way, the smaller figure is used."""
    hz=440*2**((root-69)/12)
    if name in UNTUNED or len(m)<2400: return 0.
    a=spectral_pitch(m,hz,1 if name=='glock' else 8)
    if name=='glock': return -a
    b=lag_pitch(m,hz)
    if b is None: return 0.
    if abs(a-b)<=9: return -(a+b)/2
    return -min(a,b,key=abs) if a*b>0 and min(abs(a),abs(b))>12 else 0.


def loop_points(x,start,end):
    """The two places in [start,end) that match best over a crossfade, preferring a long loop."""
    fade=int(min(.2*RATE,(end-start)/6))
    m=x.mean(1)
    best=(-9,0,0)
    for stop in range(end,max(end-int(.45*RATE),start+3*fade),-int(.05*RATE)):
        a=m[stop-fade:stop]
        far=stop-max(int(.45*(end-start)),2*fade)
        if far-start<=fade: continue
        seg=m[start:far]
        c=signal.fftconvolve(seg,a[::-1],'valid')
        e=np.sqrt(np.maximum(signal.fftconvolve(seg**2,np.ones(fade),'valid'),1e-12)*(a@a))
        r=c/e-.06*np.arange(len(c))/max(len(c),1)
        i=int(r.argmax())
        if r[i]>best[0]: best=(float(r[i]),start+i+fade,stop)
    return best[1],best[2],fade,max(0.,min(best[0],1.))


def bake(item):
    name,art,root,dyn,mode=mapping(item)
    h=item[3]
    dest=f'{name}/{art}/{h}.wav'
    x=source(CACHE/(h+'.wav'))
    x=signal.sosfiltfilt(signal.butter(2,18 if root<36 else 30,'high',fs=RATE,output='sos'),x-x.mean(0),axis=0)
    p=loudness(x)
    fast=smooth(p,.012*RATE)
    # The attack is heard when it nears its settled level, not at the first breath of bow or air.
    first=int(np.argmax(fast>fast.max()*.004))
    if mode=='loop':
        body=smooth(p,.4*RATE)
        level=float(np.median(body[first+int(.3*RATE):max(first+int(.35*RATE),int(len(p)*.6))]))
        onset=first+int(np.argmax(fast[first:]>level*.16))
    else:
        level=float(smooth(p,.05*RATE).max())
        onset=first+int(np.argmax(fast[first:]>fast.max()*.2))
    trim=max(0,onset-int(.108*RATE))
    x=x[trim:]
    p=p[trim:]
    onset-=trim
    row={}
    if mode=='loop':
        body=smooth(p,.12*RATE)
        held=np.nonzero(body>level*.45)[0]
        tail=max(int(held[-1])-int(.05*RATE),onset+int(.6*RATE))
        body=10*np.log10(smooth(p,.5*RATE))
        want=10*math.log10(level)
        # Even out the swell of the held part so that its loop does not pump. The attack keeps its shape.
        ramp=np.clip((np.arange(len(p))-onset-.15*RATE)/(.5*RATE),0,1)
        hold=min(tail-int(.25*RATE),len(p)-1)
        gain=np.clip(want-body,-7,7)
        gain[hold:]=gain[hold]
        gain=smooth(gain*ramp+60,.25*RATE)-60
        x=x*10**(gain/20)[:,None]
        start,stop,fade,match=loop_points(x,min(onset+int(.35*RATE),tail//3),tail-int(.08*RATE))
        if stop<=start+4: raise ValueError(f'no loop in {item[2]}')
        # The crossfade writes over the end of the loop. The ending behind it stays as recorded.
        t=np.linspace(0,math.pi/2,fade)
        norm=np.sqrt(1+2*match*np.cos(t)*np.sin(t))
        ending=x[stop-fade:].copy()
        looped=x[:stop].copy()
        looped[stop-fade:]=(looped[stop-fade:]*np.cos(t)[:,None]+x[start-fade:start]*np.sin(t)[:,None])/norm[:,None]
        x=np.concatenate([looped,ending])
        tail=stop+fade+(tail-stop)
        row=dict(loop=[start,stop],tail=tail)
        level=float(np.mean(loudness(x)[start:stop]))
        tone=x[start:stop].mean(1)
        floor=level*10**-6.2
        last=len(x)
        q=smooth(loudness(x[tail:]),.05*RATE)
        quiet=np.nonzero(q>floor)[0]
        last=min(last,tail+int(quiet[-1])+int(.12*RATE)) if len(quiet) else last
        # A diminuendo that runs on for seconds would blur what follows.
        last=min(last,tail+int(1.8*RATE))
        x=x[:last]
        # A recording that was cut or looped by its makers has no ending to play.
        if last-tail<.2*RATE: del row['tail']
    else:
        level=float(smooth(p,.05*RATE).max())
        tone=x[onset+int(.02*RATE):onset+int(1.2*RATE)].mean(1)
        q=smooth(p,.05*RATE)
        x=x[:min(len(x),int(np.nonzero(q>level*10**-7)[0][-1])+int(.1*RATE))]
    x=x.copy()
    a=min(onset//2+1,int(.012*RATE)) if onset>200 else 48
    x[:a]*=np.sin(np.linspace(0,math.pi/2,a))[:,None]**2
    b=min(len(x)//4,int((.06 if mode!='loop' else .9 if last-tail>1.7*RATE else .12)*RATE))
    x[-b:]*=np.cos(np.linspace(0,math.pi/2,b))[:,None]**2
    if name=='timpani':
        cents=100*(root-TIMPANI[art][int(item[2].split('Timpani')[-1][0])-1])
    else:
        cents=tuning(name,art,tone,root)
        # A label can be a semitone out. Name the zone after what it sounds.
        shift=round(-cents/100)
        root+=shift
        cents+=100*shift
    peak=float(np.abs(x).max())
    mean,slope,centre=LEVELS[name]['sus' if art=='vib' else art]
    # save() scales the file to 30000/32768 of full scale.
    gain=mean+slope*(root-centre)-10*math.log10(level)-20*math.log10(30000/32768/peak)
    if gain>15: return None  # A take with next to nothing on it but its attack.
    save(OUT/dest,list(x.T))
    return dict(id=name,art=art,root=root,layer=dyn,mode=mode,file=dest,onset_ms=round(onset/48,3),
                gain_db=round(gain,2),tune_cents=round(cents,1),
                release_ms=RELEASE.get(name,260),
                xfade='dyn' if name in ('violins','violas','celli','basses') else 'pick',**row)

def manifest(rows):
    from collections import defaultdict, Counter
    groups=defaultdict(list)
    for row in rows: groups[row['id'],row['art']].append(row)
    report=['# Recorded coverage at 48 kHz','','Patch | Art | MIDI | Roots | Layers/root | RR/layer','---|---|---|---|---|---']
    for (name,art),zones in sorted(groups.items()):
        roots=sorted(set(z['root'] for z in zones))
        layers=defaultdict(Counter)
        for z in zones:
            r=z['root']
            i=roots.index(r)
            z['lo']=(roots[i-1]+r)//2+1 if i else r-3
            z['hi']=(roots[i+1]+r)//2 if i+1<len(roots) else r+3
            if name in ('gran_cassa','cymbals'): z.update(lo=0,hi=127,unpitched=True)
            layers[r][z['layer']]+=1
        for z in zones:
            levels=sorted(layers[z['root']])
            z['layer']=levels.index(z['layer'])
        def span(values):
            v=list(values)
            return f'{min(v)}-{max(v)}'
        report.append(f"{name} | {art} | {min(z['lo'] for z in zones)}-{max(z['hi'] for z in zones)} | {len(roots)} | {span(map(len,layers.values()))} | {span(n for l in layers.values() for n in l.values())}")
    report.extend(['', '## Sparse mappings', '',
                   'Prefer other registers on the following MIDI keys. The closest root is more than two semitones away.',
                   'A soloist borrows neighbour alternates within two semitones, a section within five.', ''])
    for (name, art), zones in sorted(groups.items()):
        wide = {k: z['root'] for z in zones if not z.get('unpitched')
                for k in range(z['lo'], z['hi'] + 1) if abs(k - z['root']) > 2}
        if wide:
            pairs = ', '.join(f'{key} from {wide[key]}' for key in sorted(wide))
            report.append(f'- {name} @{art} uses {pairs}')
    report.extend(['', 'The o2_horn_solo and o2_horns instruments share horns. '
                   'The choir patch is female and choir_men is male. '
                   'Marcato and sforzando use shaped sustains.'])
    (OUT/'COVERAGE.md').write_text('\n'.join(report)+'\n\nLegato uses scripted sustain transitions. A held note ends with its own recorded ending, except in the choirs, which have none.\n')
    (OUT/'LICENSES.md').write_text(f"""# Local recordings and modifications

Versilian Studios, VSCO 2 Community Edition, CC0 1.0
https://github.com/{SOURCES[0][0]}/tree/{SOURCES[0][1]}
https://creativecommons.org/publicdomain/zero/1.0/

Mattias Westlund, Sonatina Symphonic Orchestra, chorus and chimes, CC Sampling Plus 1.0
https://github.com/{SOURCES[1][0]}/tree/{SOURCES[1][1]}
https://creativecommons.org/licenses/sampling+/1.0/
Samples resampled, trimmed, normalized and looped for private local playback.

Bogdan Ioan Bacila and Hyunkook Lee, University of Huddersfield, 360 BRIR and FOA impulse-response database, C6m.
https://zenodo.org/records/2641166 CC BY 4.0 https://creativecommons.org/licenses/by/4.0/
AmbiX decoded to stereo cardioids, direct arrival removed, high-passed, normalized and faded.
""")
    tmp=OUT/'pack.tmp'
    tmp.write_text('version = 1\n'+''.join('\n[[zone]]\n'+''.join(f'{k} = {json.dumps(v)}\n' for k,v in z.items()) for z in rows))
    tmp.replace(OUT/'pack.toml')

if __name__=='__main__':
    download()
    hall()
    with ProcessPoolExecutor(min(12,os.cpu_count() or 4)) as pool:
        rows=[r for r in pool.map(bake,inventory(),chunksize=8) if r]
    manifest(rows)
    print(len(rows),'zones')
