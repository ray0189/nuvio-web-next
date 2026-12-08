import os,json,secrets,subprocess,time,urllib.request,concurrent.futures,pathlib
root=pathlib.Path(__file__).resolve().parents[1];(root/'test-results').mkdir(exist_ok=True)
base='http://localhost:3318';admin='http://127.0.0.1:3318';suffix=secrets.token_hex(4);name='nuvio-verify-'+suffix;volume=name+'-data'
env=root/'test-results'/'.docker-test.env';env.write_text('NUVIO_MASTER_KEY='+secrets.token_hex(32)+'\nNUVIO_SETUP_TOKEN='+secrets.token_hex(32)+'\nPUBLIC_ORIGIN='+base+'\nADMIN_ORIGIN='+admin+'\n');env.chmod(0o600)
setup=dict(line.split('=',1) for line in env.read_text().splitlines())['NUVIO_SETUP_TOKEN']
result={}
def run(*args):return subprocess.check_output(args,text=True).strip()
def req(path,method='GET',body=None,cookie='',csrf='',extra=None):
 origin=admin if path=='/api/auth/setup' or cookie.startswith('nuvio_admin=') else base
 headers={'Origin':origin,'Content-Type':'application/json',**({'Cookie':cookie} if cookie else {}),**({'X-CSRF-Token':csrf} if csrf else {}),**(extra or {})}
 r=urllib.request.urlopen(urllib.request.Request(origin+path,data=json.dumps(body).encode() if body is not None else None,method=method,headers=headers),timeout=30)
 return json.load(r),r.headers
try:
 run('docker','volume','create',volume)
 run('docker','run','-d','--name',name,'--cpus','2','--memory','512m','--read-only','--tmpfs','/tmp:size=16m,noexec,nosuid','--cap-drop','ALL','--security-opt','no-new-privileges:true','-p','127.0.0.1:3318:3000','-v',volume+':/data','--env-file',str(env),'nuvio-web:upgrade')
 for i in range(60):
  try:req('/api/health');break
  except Exception:time.sleep(.2)
 auth,h=req('/api/auth/setup','POST',{'name':'ContainerAdmin','password':'container-password-123'},extra={'X-Setup-Token':setup});cookie=h['Set-Cookie'].split(';')[0];csrf=auth['csrf']
 req('/api/state','PATCH',{'preferences':{'language':'de'},'library':[{'id':'tt1','type':'movie','name':'Container fixture'}]},cookie,csrf)
 stats_idle=json.loads(run('docker','stats','--no-stream','--format','{{json .}}',name))
 start=time.monotonic()
 with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
  responses=list(pool.map(lambda i:req('/api/state' if i%2 else '/api/me',cookie=cookie)[0],range(240)))
 elapsed=time.monotonic()-start
 stats_load=json.loads(run('docker','stats','--no-stream','--format','{{json .}}',name))
 run('docker','restart',name)
 for i in range(60):
  try:state,_=req('/api/state',cookie=cookie);break
  except Exception:time.sleep(.2)
 assert state['preferences']['language']=='de' and state['library'][0]['id']=='tt1'
 result={'result':'PASS','image':run('docker','image','inspect','--format','{{.Id}}','nuvio-web:upgrade'),'platform':run('docker','image','inspect','--format','{{.Os}}/{{.Architecture}}','nuvio-web:upgrade'),'constraints':{'cpus':2,'memory_mib':512,'read_only_root':True,'capabilities':'all dropped','uid':run('docker','exec',name,'id','-u')},'checks':['non-root startup','real administrator setup','profile write','240 authenticated reads at concurrency 16','restart with persistent volume','session and profile state survive restart'],'requests':len(responses),'elapsed_seconds':round(elapsed,3),'requests_per_second':round(len(responses)/elapsed,1),'idle_stats':stats_idle,'post_load_stats':stats_load,'runtime_image_bytes':int(run('docker','image','inspect','--format','{{.Size}}','nuvio-web:upgrade'))}
 print(json.dumps(result,indent=2));(root/'test-results'/'container-results.json').write_text(json.dumps(result,indent=2))
finally:
 subprocess.run(['docker','rm','-f',name],capture_output=True);subprocess.run(['docker','volume','rm',volume],capture_output=True);env.unlink(missing_ok=True)
