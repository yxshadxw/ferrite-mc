"""The stall in numbers: world.py squares, then what still works, whether it recovers."""
import sys, time, re; sys.path.insert(0,'.')
from lab import Lab
kind,step,squares=sys.argv[1],int(sys.argv[2]),int(sys.argv[3])
with Lab(kind,"/home/user/lab-t",flat=False) as lab:
    lab.rcon.socket.settimeout(30)
    def q(c):
        t=time.monotonic(); r=lab.run(c); return r.strip()[:70],round(time.monotonic()-t,2)
    def cpu(s=4):
        a=lab.cpu(); time.sleep(s); return round((lab.cpu()-a)/s*100)
    good=0
    for i in range(squares):
        x0=4096+(i%8)*step; z0=4096+i//8*step; t=time.monotonic()
        lab.run(f"forceload add {x0} {z0} {x0+255} {z0+255}")
        w=[(x0+x*16,z0+z*16) for x in range(16) for z in range(16)]
        while w and time.monotonic()<t+(8 if kind=="ferrite" else 30):
            if "passed" in lab.run(f"execute if loaded {w[-1][0]} 64 {w[-1][1]}"): w.pop()
            else: time.sleep(.01)
        if w: break
        good+=1
    print(kind,"step",step,"squares finished",good,"left of next",len(w),"cpu%",cpu(),"rss",round(lab.memory()),flush=True)
    a=q("time query gametime"); time.sleep(2); print(a,q("time query gametime"))
    if kind=="ferrite":
        n=0
        for x in range(16):
            n+="passed" in lab.run(f"execute if loaded {4096+x*16} 64 4096")
        print("first row of first square still loaded",n,"/16")
        lab.join("Late"); lab.run("tp Late 100000 200 100000"); t=time.monotonic(); ok=False
        while time.monotonic()<t+15 and not ok: ok="passed" in lab.run("execute if loaded 100000 64 100000"); time.sleep(.1)
        print("a player far away gets ground:",ok,round(time.monotonic()-t,1))
        print("cpu after 10 s",cpu(8))
        x0=4096+((good)%8)*step; z0=4096+good//8*step
        for k in range(0,good-3):
            xx=4096+((good-k)%8)*step; zz=4096+(good-k)//8*step
            print(q(f"forceload remove {xx} {zz} {xx+255} {zz+255}"))
        time.sleep(8); print("after removing all but 4 squares: cpu",cpu(), "new far chunk:", q("forceload add 200000 200000"), time.sleep(3), q("execute if loaded 200000 64 200000"))
        print(q("save-all flush"))
    print("stop s",round(lab.stop(),1))
