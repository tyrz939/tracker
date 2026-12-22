"""Build local Orchestra 2 assets. Run from repository root with Python 3.13."""
from pathlib import Path
import hashlib, json, math, re, struct, time, wave, zipfile, io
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
                if part in ('vib','expvib','harmonm-sus','susnv') and name!='flute': continue
                if name=='flute' and part!='susnv' and part!='stac': continue
                if name=='trumpets' and part=='susvib': continue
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
    from array import array
    path.parent.mkdir(parents=True,exist_ok=True)
    peak=max(max(max(c),-min(c)) for c in channels)
    scale=30000/max(peak,1e-10)
    pcm=array('h',[0])* (len(channels)*len(channels[0]))
    for i,c in enumerate(channels):
        pcm[i::len(channels)]=array('h',(round(v*scale) for v in c))
    with wave.open(str(path),'wb') as w:
        w.setparams((len(channels),2,48000,0,'NONE','NONE'))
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


def mapping(item):
    name,part,p,h,_=item
    art={'pizzt':'pizz','stacc':'stac','straightm-sus':'mute','rolls':'roll','susp':'roll'}.get(part,part)
    if art not in ('spic','pizz','trem','stac','mute','roll'): art='sus'
    if name=='choir' and '-male-' in p: name='choir_men'
    # Approximate fundamentals from the five drum recordings, low to high.
    # Their pitch fluctuates between strikes. The digit is a drum ID.
    if name=='timpani': root=[42,46,49,52,54][int(p.split('Timpani')[-1][0])-1]
    elif name in ('gran_cassa','cymbals'): root=60
    else:
        # VSCO's pitched directories use C3 for middle C except harp.
        # Sonatina and VSCO harp use scientific pitch notation.
        note,octave=re.search(r'[_-]([a-g]#?)(\d)',p.split('/')[-1],re.I).groups()
        root=12*(int(octave)+(1 if name in ('harp','bells','choir','choir_men') else 2))+'C C# D D# E F F# G G# A A# B'.split().index(note.upper())
    v=re.search(r'_v(\d)',p)
    dyn=v[1] if v else '1'
    if name in ('gran_cassa','cymbals'):
        mark=re.search(r'_(ppp|pp|p|mp|mf|fff|ff|f)_',p)
        dyn='ppp pp p mp mf f ff fff'.split().index(mark[1])+1 if mark else 5
    mode='ring' if name in ('harp','bells','glock','gran_cassa','cymbals','timpani') else 'oneshot' if art in ('stac','spic','pizz') else 'loop'
    return name,art,root,int(dyn),mode

def resample(c,rate):
    mean=sum(c)/len(c)
    c=[x-mean for x in c]
    c.extend([c[-1]]*2)
    out=[]
    for i in range(int((len(c)-2)*48000/rate)):
        j,t=divmod(i*rate,48000)
        t/=48000
        a,b,d,e=c[j-1] if j else c[0],c[j],c[j+1],c[j+2]
        out.append(b+.5*t*(d-a+t*(2*a-5*b+4*d-e+t*(3*(b-d)+e-a))))
    return out

def sustain(channels):
    n=len(channels[0])
    fade=min(n//8,7200)
    end=n*3//4
    def error(k):
        return sum((c[end-i]-c[k-i])**2 for c in channels for i in range(1,fade,67))
    start=min(range(n//4,n//2,max(1,n//1000)),key=error)
    start=min(range(start-128,start+129),key=error)
    for i in range(fade):
        t=math.pi*.5*i/(fade-1)
        for c in channels:
            c[end-fade+i]=c[end-fade+i]*math.cos(t)+c[start-fade+i]*math.sin(t)
    return [start,end]

def bake(item):
    name,art,root,dyn,mode=mapping(item)
    h=item[3]
    dest=f'{name}/{art}/{h}.wav'
    with wave.open(str(CACHE/(h+'.wav'))) as w:
        n=w.getsampwidth()
        count=w.getnchannels()
        raw=w.readframes(w.getnframes())
        if n==2: samples=memoryview(raw).cast('h')
        elif n==3: samples=[int.from_bytes(raw[i:i+3],'little',signed=True) for i in range(0,len(raw),3)]
        else: raise ValueError(item)
        channels=[resample(samples[i::count],w.getframerate()) for i in range(count)]
    peak=max(max(max(c),-min(c)) for c in channels)
    onset=min(next(i for i,x in enumerate(c) if abs(x)>=peak*.08) for c in channels if max(map(abs,c))>=peak*.08)
    trim=max(0,onset-5280)
    channels=[c[trim:] for c in channels]
    for c in channels:
        for i in range(240):
            c[i]*=i/240
            c[-1-i]*=i/240
    loop=sustain(channels) if mode=='loop' else None
    rms=math.sqrt(sum(x*x for x in channels[0][:48000])/min(48000,len(channels[0])))
    gain=max(-12,min(2,20*math.log10(.14*peak/max(1,rms))))
    save(OUT/dest,channels)
    return dict(id=name,art=art,root=root,layer=dyn,mode=mode,file=dest,onset_ms=round((onset-trim)/48,3),
                gain_db=round(gain,2),tune_cents=0,release_ms=220,xfade='dyn' if name in ('violins','violas','celli','basses') else 'pick',
                **({'loop':loop} if loop else {}))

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
            z['lo']=(roots[i-1]+r)//2+1 if i else r-2
            z['hi']=(roots[i+1]+r)//2 if i+1<len(roots) else r+2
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
                   'Neighbour alternates are restricted to two semitones.', ''])
    for (name, art), zones in sorted(groups.items()):
        wide = {k: z['root'] for z in zones if not z.get('unpitched')
                for k in range(z['lo'], z['hi'] + 1) if abs(k - z['root']) > 2}
        if wide:
            pairs = ', '.join(f'{key} from {wide[key]}' for key in sorted(wide))
            report.append(f'- {name} @{art} uses {pairs}')
    report.extend(['', 'The o2_horn_solo and o2_horns instruments share horns. '
                   'The choir patch is female and choir_men is male. '
                   'Marcato and sforzando use shaped sustains.'])
    (OUT/'COVERAGE.md').write_text('\n'.join(report)+'\n\nLegato uses scripted sustain transitions. No recorded releases.\n')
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
    with ProcessPoolExecutor(8) as pool:
        rows=[]
        for i,row in enumerate(pool.map(bake,inventory())):
            rows.append(row)
            if i%50==0: print('baked',i,flush=True)
    manifest(rows)

