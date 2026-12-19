import json, math, sys, glob, os
C=[[0.30,0.06],[0.70,0.06],[0.70,0.94],[0.30,0.94],[0.05,0.50]]
PU=[410.0,410.0/1.793]
MU=[[(u-.5)*PU[0],(v-.5)*PU[1]] for u,v in C]
NAMES={1:'wrist-roll',2:'wrist-flicks',3:'head-orbit',4:'both',5:'stick-turn',6:'snap-turn',7:'sideways'}
def qm(q):
    w,x,y,z=q
    return [[1-2*(y*y+z*z),2*(x*y-w*z),2*(x*z+w*y)],[2*(x*y+w*z),1-2*(x*x+z*z),2*(y*z-w*x)],[2*(x*z-w*y),2*(y*z+w*x),1-2*(x*x+y*y)]]
def then(R,p,R2,p2):
    Rn=[[sum(R[i][k]*R2[k][j] for k in range(3)) for j in range(3)] for i in range(3)]
    pn=[p[i]+sum(R[i][k]*p2[k] for k in range(3)) for i in range(3)]
    return Rn,pn
def dot(a,b): return sum(x*y for x,y in zip(a,b))
def sub(a,b): return [x-y for x,y in zip(a,b)]
def covered(eye_p, frame, unit, card, half):
    FR,Fp=frame; CR,Cp=card
    x=[CR[i][0] for i in range(3)]; y=[CR[i][1] for i in range(3)]; z=[CR[i][2] for i in range(3)]
    n=0
    for mu in MU:
        loc=[mu[0]*unit,-mu[1]*unit,0]
        p=[Fp[i]+sum(FR[i][k]*loc[k] for k in range(3)) for i in range(3)]
        ray=sub(p,eye_p); al=dot(ray,z)
        if abs(al)<1e-6: continue
        k=dot(sub(Cp,eye_p),z)/al
        if k<=0: continue
        hit=sub([eye_p[i]+ray[i]*k for i in range(3)],Cp)
        if abs(dot(hit,x))<=half[0] and abs(dot(hit,y))<=half[1]: n+=1
    return n
s,c=math.sin(math.radians(13)),math.cos(math.radians(13))
UNDER=([[1,0,0],[0,c,-s],[0,s,c]],[0,-0.25,-1.05])
label={r['file']:r['label'] for r in json.load(open(sys.argv[1]+'/held-turn.json'))['recordings']}
for f in sorted(glob.glob(sys.argv[1]+'/rec/*.jsonl')):
    step=None; plane=None; head=None; per={}
    for l in open(f):
        try: r=json.loads(l)
        except: continue
        k=r.get('k')
        if k=='s': step=(r['m'],r['fast'])
        elif k=='p' and r.get('e')==0: plane=(r['m'],r['u']) if r.get('m') else None
        elif k=='f' and r.get('hmd'): head=r['hmd']
        elif k=='d' and step and step[0]>0:
            st=per.setdefault(step,[0,0,0,0,0,[]])  # looks, lost, lost-with-old-card-covering, any covered
            st[0]+=1
            lost=r['nm']<4
            st[1]+=lost
            if plane and head:
                m,u=plane
                FR=[m[0:3],m[4:7],m[8:11]]; Fp=[m[3],m[7],m[11]]
                HR=qm(head[1]); Hp=head[0]
                ex=-0.032 if r['eye']==0 else 0.032
                _,ep=then(HR,Hp,[[1,0,0],[0,1,0],[0,0,1]],[ex,0,0])
                card=then(HR,Hp,*UNDER)
                cv=covered(ep,(FR,Fp),u,card,[0.3,0.3*300/960])
                st[3]+=cv>0
                st[4]+=(cv>=2)
                st[5].append(cv)
                st[2]+=(lost and cv>0)
    print(label.get(os.path.basename(f),f))
    for (m,fa),st in sorted(per.items()):
        print(f"  {NAMES[m]:13s} {'fast' if fa else 'slow'}: looks {st[0]:3d} lost {st[1]:3d}  marks under the card {st[3]:3d}  lost w/ cover {st[2]:3d}  hides>=2 {st[4]:3d} cv {sorted(set(st[5]))}")
