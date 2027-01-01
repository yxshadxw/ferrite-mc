"""Players far apart at view 10: does every player's ground stay loaded, and is the server calm?"""
import sys, time; sys.path.insert(0,'.')
from lab import Lab
kind,count=sys.argv[1],int(sys.argv[2])
with Lab(kind,"/home/user/lab-t",flat=False) as lab:
    spots=[]
    def held(x,z): return sum("passed" in lab.run(f"execute if loaded {x+a*16} 64 {z+b*16}") for a in range(-8,9,2) for b in range(-8,9,2))
    def report(tag):
        a=lab.cpu(); time.sleep(5); c=round((lab.cpu()-a)/5*100)
        print(kind,tag,"cpu%",c,"rss",round(lab.memory()),"of 81 looked at, loaded per player:",[held(*s) for s in spots],flush=True)
    for i in range(count):
        lab.join(f"P{i}"); x,z=3000+i%4*2000,3000+i//4*2000; spots.append((x,z))
        lab.run(f"tp P{i} {x} 200 {z}"); t=time.monotonic()
        while held(x,z)<81 and time.monotonic()<t+(12 if kind=="ferrite" else 30): time.sleep(.2)
        if i+1 in (8,count-4): report(f"{i+1} players")
    time.sleep(8); report(f"{count} players"); 
