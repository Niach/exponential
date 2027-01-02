# Encrypted chats for the run: made-up content, keys made here (they stay in
# $RUN_DIR/keys.json and end with the run). server.sh starts it.
import json, subprocess, urllib.request, uuid, sys, os, shlex, http.cookiejar
RUN=os.environ["RUN_DIR"]; M=os.environ["MEDIA"]; HERE=os.path.dirname(os.path.abspath(__file__)); B="http://localhost:5213"
R=sys.argv[1]; ME="screenshot-demo-alex"; OTHER="screenshot-demo-starter"
def tool(j): return json.loads(subprocess.run([os.environ["SEALTOOL"]],input=json.dumps(j),capture_output=True,text=True,check=True).stdout)
def sql(s):
    r=subprocess.run([*shlex.split(os.environ["PSQL"]),"-v","ON_ERROR_STOP=1","-qAt"],input=s,capture_output=True,text=True)
    if r.returncode: sys.exit(r.stderr[:800])
    return r.stdout.strip()
# A finished chat of the demo account to copy the plain columns from.
TPL,TEAM=sql(f"select id, team_id from sessions where id=root_id and user_id='{ME}' and agent_id is null and app_id is null and ended_at is null order by created_at limit 1").split("|")
# The second account: in the same team, past the first-run wizard.
sql(f"update users set onboarding_completed_at=now() where id='{OTHER}'; insert into team_members(id,team_id,user_id,role) select gen_random_uuid(),'{TEAM}','{OTHER}','member' where not exists (select 1 from team_members where team_id='{TEAM}' and user_id='{OTHER}')")
q=lambda s:"'"+s.replace("'","''")+"'"
op=urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
def post(p,data,h): return op.open(urllib.request.Request(B+p,data=data,headers={"Origin":B,**h})).read()
post("/api/auth/sign-in/email",json.dumps({"email":"demo@exponential.at","password":"screenshots-demo"}).encode(),{"Content-Type":"application/json"})
def up(sid,path,sealed,name="file",typ="application/octet-stream"):
    b=uuid.uuid4().hex; d=open(path,"rb").read()
    body=(f'--{b}\r\nContent-Disposition: form-data; name="sealed"\r\n\r\n1\r\n' if sealed else '').encode()+f'--{b}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\nContent-Type: {typ}\r\n\r\n'.encode()+d+f'\r\n--{b}--\r\n'.encode()
    a=json.loads(post(f"/api/sessions/{sid}/files",body,{"Content-Type":"multipart/form-data; boundary="+b}))
    return a.get("attachmentId") or a.get("id") or a["attachment"]["id"]
keys={}
T=["Pictures from the site visit","Clip, note and report","Files that don't open","Removed and damaged files","Pick a front page","Plan for the front page","Large files","Plain files as today","Long page"]
def chat(title,share=True,owner=None):
    sid=str(uuid.uuid4()); k=tool({"op":"key"}); keys[title]={"root":sid,"secret":k["secret"]}
    cols=[c for c in sql("select column_name from information_schema.columns where table_name='sessions' and is_generated='NEVER' order by ordinal_position").split("\n")]
    over={"id":q(sid),"root_id":q(sid),"user_id":q(owner or ME),"title":q(title),"seal_public_key":q(k["public"]),"seal_epoch":"1","blocked":"null","needs_input":"false","digest":"null","shared":"true" if share else "false","status":"'idle'","branch":"null","repository_id":"null","created_at":"now()","updated_at":"now()","last_turn_at":"now()"}
    sql(f"insert into sessions ({','.join(cols)}) select {','.join(over.get(c,c) for c in cols)} from sessions where id='{TPL}'")
    n=sql(f"select id from conversations where session_id='{sid}'")
    if not n: n=str(uuid.uuid4()); sql(f"insert into conversations(id,team_id,kind,session_id,shared,owner_id) values('{n}','{TEAM}','session','{sid}',{'true' if share else 'false'},'{owner or ME}')")
    return {"id":sid,"pub":k["public"],"conv":n,"n":0,"share":share}
def seal(c,file,name,typ,poster=None,tamper=None,**kw):
    t=RUN+"/seal-"+uuid.uuid4().hex; r=tool({"op":"file","source":M+"/"+file,"target":t})
    if tamper:
        d=bytearray(open(t,"rb").read()); d[tamper]^=3; open(t,"wb").write(d)
    a=up(c["id"],t,True); os.unlink(t)
    f={"attachmentId":a,**r,"name":name,"type":typ,**kw}
    if poster:
        p=seal(c,poster,"p","image/jpeg"); f["poster"]={k:p[k] for k in("attachmentId","fileId","key","size")}
    return f
# RUN_PLAIN: the same chats with ordinary files and messages.
if os.environ.get("RUN_PLAIN"):
    def seal(c,file,name,typ,poster=None,tamper=None,**kw): return {"attachmentId":up(c["id"],M+"/"+file,False,os.path.basename(name),typ),"name":os.path.basename(name),"type":typ}
def ids(fs): return [x for f in fs for x in ([f["attachmentId"]]+([f["poster"]["attachmentId"]] if "poster" in f else []))]
def row(c,who,body="",card=None,named=()):
    mid=str(uuid.uuid4()); c["n"]+=1
    kind,aid,asid=("user",q(ME),"null") if who=="me" else ("agent","null",q(c["id"]))
    arr="array["+",".join(map(q,named))+"]::uuid[]" if named else "null"
    sql(f"""insert into messages(id,root_id,team_id,shared,owner_id,author_kind,author_id,author_session_id,body,card,conversation_id,session_id,attachment_ids,consumed_at,delivered_at,created_at)
      values('{mid}','{c['id']}','{TEAM}',{'true' if c['share'] else 'false'},'{ME}','{kind}',{aid},{asid},{q(body)},{q(json.dumps(card))+'::jsonb' if card else 'null'},'{c['conv']}','{c['id']}',{arr},now(),now(),now()-interval '30 minutes'+interval '{c['n']} minutes');"""
      +(f"update attachments set message_id='{mid}' where id=any({arr});" if named else ""))
    return mid
def say(c,who,text,files,named=None):
    if os.environ.get("RUN_PLAIN"):
        lines=[f"![image](/api/attachments/{f['attachmentId']})" for f in files if f["type"] in ("image/png","image/jpeg")]+[f"[{f['name']}](/api/attachments/{f['attachmentId']})" for f in files if f["type"] not in ("image/png","image/jpeg")]
        return row(c,who,(text+"\n\n" if text else "")+"\n".join(lines),None,ids(files))
    sender=ME if who=="me" else "session:"+c["id"]
    row(c,who,tool({"op":"message","public":c["pub"],"rootId":c["id"],"sender":sender,"text":text,"files":files}),None,ids(files) if named is None else named)
def card(c,card,files):
    if os.environ.get("RUN_PLAIN"): return row(c,"agent","",card,ids(files))
    row(c,"agent","",tool({"op":"card","public":c["pub"],"rootId":c["id"],"card":card,"files":files}),ids(files))

c=chat("Pictures from the site visit")
say(c,"me","Two pictures from today, please compare them.",[seal(c,"chart.png","Büro 1.png","image/png",width=1600,height=1000),seal(c,"photo.jpg","photo.jpg","image/jpeg",width=1200,height=1600)])
say(c,"agent","The first one has more detail. Here it is again with my marks.",[seal(c,"chart.png","marked.png","image/png",width=1600,height=1000)])
c=chat("Clip, note and report")
say(c,"me","A clip, a voice note and the report.",[seal(c,"clip.mp4","clip.mp4","video/mp4",poster="poster.jpg",width=1280,height=720,durationMs=6000),seal(c,"note.m4a","note.m4a","audio/mp4",durationMs=5000),seal(c,"report.pdf","../../Library/Report?.pdf","application/pdf")])
say(c,"agent","",[seal(c,"fake.png","holiday.png","image/png"),seal(c,"chart.png","page.svg","image/svg+xml")])
c=chat("Files that don't open")
if not os.environ.get("RUN_PLAIN"):
    f=seal(c,"chart.png","a.png","image/png",width=1600,height=1000); g=seal(c,"photo.jpg","b.jpg","image/jpeg");
    bad=dict(g,key=f["key"])
    body=subprocess.run(["bun",HERE+"/refused.ts"],input=json.dumps({"pub":c["pub"],"c":{"rootId":c["id"],"sender":ME,"text":"Here are the two drafts for the front page.","files":[f,bad]}}),capture_output=True,text=True,check=True,cwd=R).stdout.strip()
    row(c,"me",body,None,ids([f,g]))
    body=subprocess.run(["bun",HERE+"/refused.ts"],input=json.dumps({"pub":c["pub"],"c":{"rootId":c["id"],"sender":"session:"+c["id"],"text":"And my version of the second one.","files":[f,bad]}}),capture_output=True,text=True,check=True,cwd=R).stdout.strip()
    row(c,"agent",body,None,ids([]))
else: say(c,"me","Here are the two drafts for the front page.",[seal(c,"chart.png","a.png","image/png"),seal(c,"photo.jpg","b.jpg","image/jpeg")])
c=chat("Removed and damaged files")
f=seal(c,"chart.png","gone.png","image/png",width=1600,height=1000); g=seal(c,"photo.jpg","kept.jpg","image/jpeg",width=1200,height=1600)
say(c,"me","One picture was removed.",[f,g],[g["attachmentId"]])
say(c,"agent","This one is damaged.",[seal(c,"chart.png","damaged.png","image/png",tamper=200000,width=1600,height=1000),seal(c,"report.pdf","damaged.pdf","application/pdf",tamper=4000)])
c=chat("Pick a front page")
a=seal(c,"chart.png","A.png","image/png",width=1600,height=1000); b=seal(c,"photo.jpg","B.jpg","image/jpeg",width=1200,height=1600)
card(c,{"kind":"question","question":"Which front page?","text":"The first draft: ![Draft A](upload:web-a)","options":["Draft A","Draft B"],"custom":True,"answer":None,"pictures":[{"label":"web-a","attachmentId":a["attachmentId"]},{"label":"web-b","attachmentId":b["attachmentId"]}]},[a,b])
c=chat("Plan for the front page")
a=seal(c,"chart.png","A.png","image/png",width=1600,height=1000); b=seal(c,"photo.jpg","B.jpg","image/jpeg",width=1200,height=1600)
card(c,{"kind":"plan","plan":"## New front page\n\nThe header gets a picture.\n\n![Header](upload:web-a)\n\nThe footer stays.","decision":None,"pictures":[{"label":"web-a","attachmentId":a["attachmentId"]},{"label":"web-b","attachmentId":b["attachmentId"]}]},[a,b])
c=chat("Large files")
say(c,"me","The archive and the long clip.",[seal(c,"big.zip","archive.zip","application/zip"),seal(c,"big.mp4","long clip.mp4","video/mp4",poster="poster.jpg",width=1920,height=1080,durationMs=12000)])
c=chat("Plain files as today")
i=up(c["id"],M+"/chart.png",False,"chart.png","image/png"); j=up(c["id"],M+"/report.pdf",False,"report.pdf","application/pdf")
row(c,"me",f"Plain picture and file.\n\n![chart.png](/api/attachments/{i})\n\n[report.pdf](/api/attachments/{j})",None,[i,j])
c=chat("Long page")
t=seal(c,"tall.png","tall.png","image/png",width=600,height=3000); b=seal(c,"chart.png","chart.png","image/png",width=1600,height=1000)
card(c,{"kind":"surface","result":True,"title":"The long page","surface":{"version":"1.0","root":{"id":"t","component":"Text","props":{"text":"The long page"}},"data":{}},"pictures":[{"label":"web","attachmentId":t["attachmentId"],"width":600,"height":3000},{"label":"web-chart","attachmentId":b["attachmentId"],"width":1600,"height":1000}]},[t,b])
long=c["id"]; c=chat("Where the long page is",owner=OTHER); row(c,"agent",f"Here it is: [the long page](~/sessions/{long})")
p=RUN+"/keys.json"; fd=os.open(p,os.O_WRONLY|os.O_CREAT|os.O_TRUNC,0o600); os.write(fd,json.dumps(keys).encode()); os.close(fd); print("seeded",len(keys))
