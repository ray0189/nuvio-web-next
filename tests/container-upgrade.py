"""Isolated 0.2 -> 0.3 -> snapshot rollback test. Never touches NAS volumes."""
import concurrent.futures,json,pathlib,secrets,subprocess,tempfile,time,urllib.request,urllib.error
root=pathlib.Path(__file__).resolve().parents[1];out=root/'test-results';out.mkdir(exist_ok=True)
port=3338;base=f'http://localhost:{port}';admin=f'http://127.0.0.1:{port}';suffix=secrets.token_hex(4);name='nuvio-upgrade-'+suffix;volume=name+'-data';tmp=pathlib.Path(tempfile.mkdtemp(prefix='nuvio-upgrade-'));env=tmp/'env';setup=secrets.token_hex(32)
env.write_text('NUVIO_MASTER_KEY='+secrets.token_hex(32)+'\nNUVIO_SETUP_TOKEN='+setup+'\nPUBLIC_ORIGIN='+base+'\nADMIN_ORIGIN='+admin+'\n');env.chmod(0o600)
def run(*args):return subprocess.check_output(args,text=True,stderr=subprocess.STDOUT).strip()
def req(origin,p,method='GET',body=None,cookie='',csrf='',extra=None):
 headers={'Origin':origin,'Content-Type':'application/json',**({'Cookie':cookie} if cookie else {}),**({'X-CSRF-Token':csrf} if csrf else {}),**(extra or {})};r=urllib.request.urlopen(urllib.request.Request(origin+'/api'+p,method=method,headers=headers,data=json.dumps(body).encode() if body is not None else None),timeout=20);return json.load(r),r.headers
def start(image):
 run('docker','run','-d','--name',name,'--cpus','2','--memory','512m','--read-only','--tmpfs','/tmp:size=16m,noexec,nosuid','--cap-drop','ALL','--security-opt','no-new-privileges:true','-p',f'127.0.0.1:{port}:3000','-v',volume+':/data','--env-file',str(env),image)
 for _ in range(100):
  try:req(base,'/health');return
  except Exception:time.sleep(.1)
 raise RuntimeError(run('docker','logs',name))
def stop():run('docker','stop',name)
def remove():run('docker','rm','-f',name)
def stats():return json.loads(run('docker','stats','--no-stream','--format','{{json .}}',name))
result={}
try:
 run('docker','volume','create',volume);start('nuvio-web:pre-upgrade-test');auth,h=req(base,'/auth/setup','POST',{'name':'LegacyAdmin','password':'legacy-password-123'},extra={'X-Setup-Token':setup});cookie=h['Set-Cookie'].split(';')[0];csrf=auth['csrf'];req(base,'/state','PATCH',{'library':[{'id':'tt1','type':'movie','name':'Preserved film'}],'preferences':{'language':'fr'},'progress':{'id':'movie:tt1','position':65,'duration':300,'title':'Preserved film','complete':False}},cookie,csrf)
 user,_=req(base,'/admin/users','POST',{'name':'LegacyViewer','password':'viewer-password-123'},cookie,csrf);inv,_=req(base,'/admin/invites','POST',{'id':user['id']},cookie,csrf);token=inv['url'].split('#join=')[1];old_stats=stats();stop();run('docker','cp',name+':/data/.',str(tmp/'snapshot'));remove()
 start('nuvio-web:upgrade');state,_=req(base,'/state',cookie=cookie);assert state['library'][0]['id']=='tt1' and state['progress']['movie:tt1']['position']==65 and state['preferences']['language']=='fr'
 auth,h=req(admin,'/auth/login','POST',{'name':'LegacyAdmin','password':'legacy-password-123'});ac=h['Set-Cookie'].split(';')[0];cs=auth['csrf'];settings,_=req(admin,'/admin/settings',cookie=ac);assert settings['schema_version']==2
 # An administrator session from the viewer domain cannot reach administration.
 try:req(base,'/admin/users',cookie=ac);raise AssertionError('Viewer administration unexpectedly accessible')
 except urllib.error.HTTPError as e:assert e.code==404
 req(base,'/auth/join','POST',{'name':'LegacyViewer','password':'redeemed-password-123','token':token})
 invitations,_=req(admin,'/admin/invites',cookie=ac);assert any(i['status']=='redeemed' for i in invitations)
 new_idle=stats();start_time=time.monotonic()
 with concurrent.futures.ThreadPoolExecutor(max_workers=16)as pool:responses=list(pool.map(lambda i:req(base,'/state' if i%2 else '/me',cookie=cookie)[0],range(240)))
 elapsed=time.monotonic()-start_time;new_loaded=stats();run('docker','restart',name)
 for _ in range(60):
  try:state,_=req(base,'/state',cookie=cookie);break
  except Exception:time.sleep(.1)
 assert state['library'][0]['id']=='tt1'
 stop();remove();run('docker','run','--rm','--entrypoint','/bin/sh','-v',volume+':/data','nuvio-web:pre-upgrade-test','-c','rm -f /data/nuvio.db-wal /data/nuvio.db-shm')
 # Restore full legacy files into a stopped container attached to the same named volume.
 run('docker','create','--name',name,'-v',volume+':/data','--env-file',str(env),'-p',f'127.0.0.1:{port}:3000','nuvio-web:pre-upgrade-test');run('docker','cp',str(tmp/'snapshot')+'/.',name+':/data/');run('docker','run','--rm','--user','0','--entrypoint','/bin/sh','-v',volume+':/data','nuvio-web:pre-upgrade-test','-c','chown -R 10001:10001 /data');run('docker','start',name)
 for _ in range(60):
  try:restored,_=req(base,'/state',cookie=cookie);break
  except Exception:time.sleep(.1)
 assert 'restored' in locals(),run('docker','logs',name)
 assert restored==state
 result={'result':'PASS','platform':run('docker','image','inspect','--format','{{.Os}}/{{.Architecture}}','nuvio-web:upgrade'),'old_image':run('docker','image','inspect','--format','{{.Id}}','nuvio-web:pre-upgrade-test'),'new_image':run('docker','image','inspect','--format','{{.Id}}','nuvio-web:upgrade'),'constraints':{'cpus':2,'memory_mib':512,'uid':10001},'checks':['real 0.2 image and pre-upgrade database','0.3 additive migration on the SAME volume and master key','legacy administrator credentials','legacy viewer session and profile state','watchlist/preferences/progress preserved','legacy invitation redeemed and retained in history','host separation','240 authenticated requests at concurrency 16','restart persistence','full database snapshot + legacy image rollback'],'requests':240,'elapsed_seconds':round(elapsed,3),'requests_per_second':round(240/elapsed,1),'old_idle':old_stats,'new_idle':new_idle,'new_post_load':new_loaded}
 (out/'upgrade-container-results.json').write_text(json.dumps(result,indent=2));print(json.dumps(result,indent=2))
finally:
 subprocess.run(['docker','rm','-f',name],capture_output=True);subprocess.run(['docker','volume','rm',volume],capture_output=True)
 import shutil;shutil.rmtree(tmp)
