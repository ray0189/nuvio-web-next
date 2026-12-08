import {api, boot, me, state, patch, refresh, accountView, profilesView} from './account.js';
import { openPlayer } from './player.js';
const content = document.querySelector('#content');
const dialog = document.querySelector('#detail');
let detailGeneration=0;
let addons=[], library=[], generation=0, catalogueAbort=new AbortController();
const save = () => patch({library:library.map(({id,type,name,description,year})=>({id,type,name,description,year}))}).catch(error=>alert(error.message));
const el = (tag, text, className) => { const n = document.createElement(tag); if(text) n.textContent = text; if(className) n.className = className; return n; };
const button = (text, action, cls) => { const n = el('button', text, cls); n.onclick = action; return n; };
async function json(url) {return api(url.replace(/^\/api/,''));}
const endpoint=(a,resource,type,id)=>'/api/resource?'+new URLSearchParams({resource,type,id});
const catalogURL=(a,type,id,query)=>'/api/resource?'+new URLSearchParams({resource:'catalog',type,id,...(query?{search:query}:{})});
const playable=url=>/^https:\/\//.test(url || '') || (/^\/api\/media\/[a-f0-9]+(?:\.vtt)?$/.test(url || '') || /^\/api\/artwork\?/.test(url || ''));
function supports(a, resource, type) { return (a.manifest.resources || []).some(r => typeof r === 'string' ? r === resource : r.name === resource && (!r.types || r.types.includes(type))); }
function message(text, error=false, parent=content) { parent.append(el('p', text, error?'error':'')); }
function cards(items, parent=content) {
  const grid = el('div', '', 'grid'); parent.append(grid);
  for(const item of items) {
    const card = button('', () => navigate(item), 'card');
    if(item.poster && playable(item.poster)) { const img=el('img','','poster'); img.src=item.poster; img.alt=item.name || 'Poster'; img.loading='lazy';img.decoding='async';img.onerror=()=>{img.remove();card.prepend(fallback(item));}; card.append(img); }
    else card.append(fallback(item));
    card.append(el('strong', item.name || item.id), el('small', item.releaseInfo || item.year || item.type || 'movie')); grid.append(card);
  }
}
async function catalogues(query, token) {
  let found=false;const view=(location.hash.slice(1)||'home').split('?')[0];
  const jobs=[];
  for(const addon of addons) for(const catalog of addon.manifest.catalogs || []) {
    if(view==='movies'&&catalog.type!=='movie'&&!catalog.type.toLowerCase().includes('collection')||view==='series'&&catalog.type!=='series'&&!catalog.type.toLowerCase().includes('collection'))continue;
    if(view==='catalog'){const p=new URLSearchParams(location.hash.split('?')[1]);if(p.get('type')!==catalog.type||p.get('id')!==catalog.id)continue;}
    const searchable=(catalog.extra || []).some(e=>e.name==='search');
    if(query && !searchable || !query && (catalog.extra || []).some(e=>e.isRequired)) continue;
    const section=el('section'); section.append(el('h2',`${catalog.name || catalog.id} · ${addon.manifest.name}`)); content.append(section);
    section.append(el('div','','catalogue-skeleton'));
    const signal=catalogueAbort.signal;
    jobs.push(async()=>{
    if('IntersectionObserver' in window)await new Promise(resolve=>{
      const observer=new IntersectionObserver(entries=>{if(entries.some(e=>e.isIntersecting)){observer.disconnect();signal.removeEventListener('abort',finish);resolve();}},{rootMargin:'800px'});
      const finish=()=>{observer.disconnect();resolve();};signal.addEventListener('abort',finish,{once:true});observer.observe(section);
      if(signal.aborted)finish();
    });
    if(signal.aborted||token!==generation)return;
    try {
      const data=await json(catalogURL(addon,catalog.type,catalog.id,query));
      if(token!==generation)return;
      section.lastChild.remove(); let items=(data.metas || []).map(m=>({...m,type:m.type || catalog.type}));if(view==='movies'||view==='series')items=items.filter(m=>m.type===(view==='movies'?'movie':'series'));
      if(items.length){if(!query && !found && (location.hash==='' || location.hash==='#home')) featured(items[0]); cards(items.slice(0,24),section);found=true;if(items.length>24){let shown=24;const moreLocal=button('Show more titles',()=>{cards(items.slice(shown,shown+24),section);shown+=24;if(shown>=items.length)moreLocal.remove();else section.append(moreLocal);});section.append(moreLocal);}
        if((catalog.extra || []).some(e=>e.name==='skip')){let skip=items.length;const more=button('Load more',async()=>{more.disabled=true;try{const url=catalogURL(addon,catalog.type,catalog.id,query)+'&skip='+skip;const data=await json(url);if(token!==generation)return;const next=(data.metas || []).map(m=>({...m,type:m.type || catalog.type}));if(next.length){cards(next,section);skip+=next.length;section.append(more);}else more.remove();}catch(e){message(e.message,true,section);}finally{more.disabled=false;}});section.append(more);}
      }else message('No titles found.',false,section);
    } catch(error) { if(token!==generation)return;section.lastChild.remove();message(`Could not load this catalogue: ${error.message}. Ask your administrator to check the manifest connection.`,true,section); }
    });
  }
  let cursor=0;await Promise.all(Array.from({length:Math.min(4,jobs.length)},async()=>{while(cursor<jobs.length&&token===generation){await jobs[cursor++]();}}));
  if(token===generation && !found && !content.querySelector('section')) message(query?'The global manifest does not provide search.':'The global manifest does not provide browsable catalogues.');
}
function featured(item) {
  const hero=el('section','','hero');
  if(item.background || item.poster) { const img=el('img'); img.src=item.background || item.poster; img.alt='';img.onerror=()=>img.remove(); hero.append(img); }
  const copy=el('div','','hero-copy');copy.append(el('h1',item.name || item.id),el('small',item.releaseInfo || item.year || ''),el('p',item.description || 'Discover your next great watch.'));
  const actions=el('div','','actions');actions.append(button('▶  Play',()=>details(item,true),'primary'),button('ⓘ  More info',()=>navigate(item)));copy.append(actions);hero.append(copy);content.prepend(hero);
}
async function details(item, autoplay=false, resumeId=null) {
  const detailToken=++detailGeneration;
  const body=document.querySelector('#detail-body');body.replaceChildren();if(!dialog.open)dialog.showModal();
  body.append(el('h1', item.name || item.id));message(item.description || '',false,body);
  body.append(button(library.some(m=>m.id===item.id)?'Remove from library':'Save to library',()=>{library=library.some(m=>m.id===item.id)?library.filter(m=>m.id!==item.id):[...library,item];save();details(item);}));
  const area=el('div');body.append(area);message('Loading details and streams…',false,area);
  let meta=item;
  for(const a of addons.filter(a=>supports(a,'meta',item.type))) { try { const d=await json(endpoint(a,'meta',item.type,item.id)); if(d.meta||d.metas){meta={...item,...(d.meta||{items:d.metas})};break;} }catch{} }
  if(detailToken!==detailGeneration||body!==document.querySelector('#detail-body') || !dialog.open)return;
  area.replaceChildren();item=meta;body.querySelector('h1').textContent=meta.name||meta.id;
  if(meta.description && meta.description!==item.description)message(meta.description,false,area);
  if(meta.items?.length || String(meta.type).toLowerCase().includes('collection')){area.append(el('h2','In this collection'));if(meta.items?.length)cards(meta.items,area);else message('This collection has no available items.',false,area);return;}
  const streams=async(id)=>{
    area.querySelector('.stream-list')?.remove();const list=el('div','','stream-list');area.append(list);message('Finding streams…',false,list);
    const results=await Promise.allSettled(addons.filter(a=>supports(a,'stream',item.type)).map(a=>json(endpoint(a,'stream',item.type,id))));
    if(!area.isConnected || !dialog.open)return;
    list.replaceChildren();
    const versions=results.flatMap(r=>r.status==='fulfilled' ? r.value.streams || [] : []);
    const stream=versions.find(source=>playable(source.url));
    if(stream) {
      dialog.close();
      const subtitles=await Promise.allSettled(addons.filter(a=>supports(a,'subtitles',item.type)).map(a=>json(endpoint(a,'subtitles',item.type,id))));
      const extra=subtitles.flatMap(r=>r.status==='fulfilled'?r.value.subtitles || []:[]);
      openPlayer({url:stream.url, title:meta.name || item.name || item.id, id:`${item.type}:${id}`, parentId:item.id, subtitles:[...(stream.subtitles || []),...extra], versions});
    } else {
      message(results.some(r=>r.status==='rejected')?'Unable to load a playable stream. Please try again.':'No browser-playable streams are available for this title.',true,list);
      list.append(button('Try again',()=>streams(id),'primary'));
    }
  };
  if(meta.videos?.length) {
    const select=el('select');select.setAttribute('aria-label','Episode');
    meta.videos.forEach(v=>{const o=el('option',`${v.season?`S${v.season} E${v.episode} · `:''}${v.title || v.name || v.id}`);o.value=v.id;select.append(o);});
    if(resumeId&&meta.videos.some(v=>v.id===resumeId))select.value=resumeId;
    area.append(select,button('▶  Play',()=>streams(select.value),'primary'));
    if(autoplay)await streams(select.value); 
  } else if(item.type==='series')message('The global manifest did not provide episode details. Ask your administrator to check its metadata configuration.',false,area);
  else {
    area.append(button('▶  Play',()=>streams(item.id),'primary'));
    if(autoplay)await streams(item.id);
  }
}
function render() {
  catalogueAbort.abort();catalogueAbort=new AbortController();
  const route=location.hash.slice(1)||'home',view=route.split('?')[0],params=new URLSearchParams(route.split('?')[1]||''),token=++generation;
  if(!view.startsWith('title/')&&dialog.open)dialog.close();content.replaceChildren();document.body.dataset.view=view;
  document.querySelectorAll('[data-view]').forEach(b=>b.classList.toggle('active',b.dataset.view===view));
  document.querySelector('#crumb').textContent=({home:'Home',search:'Search',library:'My library',account:'Account',admin:'Administration'})[view] || 'Home';
  if(view==='account')return accountView(content).catch(error=>message(error.message,true));
  if(view==='profiles')return profilesView(content);
  if(view.startsWith('title/')){const [,type,...id]=view.split('/');content.append(el('h1','Title details'));return details({type:decodeURIComponent(type),id:decodeURIComponent(id.join('/'))});}
  if(view==='library'){content.append(el('h1','My library'));return library.length?cards(library.map(m=>({...m,poster:'/api/artwork?'+new URLSearchParams({type:m.type,id:m.id})}))):message('Save a title to find it here.');}
  if(view==='collections'){content.append(el('h1','Collections'));const list=el('div','','collection-list');for(const a of addons)for(const c of a.manifest.catalogs.filter(c=>c.type.toLowerCase().includes('collection'))){list.append(button(c.name||c.id,()=>location.hash='catalog?'+new URLSearchParams({type:c.type,id:c.id})));}content.append(list);if(!list.children.length)message('The global manifest has no collection catalogues.');return;}
  if(view==='catalog'){content.append(el('h1',addons.flatMap(a=>a.manifest.catalogs).find(c=>c.type===params.get('type')&&c.id===params.get('id'))?.name||'Catalogue'));catalogues('',token);return;}
  if(view==='movies'||view==='series'){content.append(el('h1',view==='movies'?'Movies':'TV Series'));catalogues('',token);return;}
  if(view==='discover'){content.append(el('h1','Popular'));catalogues('',token);return;}
  if(view==='search'){
    content.append(el('h1','Search'));const form=el('form','','form'),input=el('input');input.placeholder='Movies, shows, people or a link';input.setAttribute('aria-label','Search titles');input.required=true;input.value=params.get('q')||'';const submit=el('button','Search','primary');form.classList.add('search-form');form.append(input,submit);content.append(form);requestAnimationFrame(()=>input.focus());
    form.onsubmit=e=>{e.preventDefault();location.hash='search?'+new URLSearchParams({q:input.value.trim()});};if(input.value)catalogues(input.value,token);return;
  }
  content.append(el('h1','Home'));
  const continuing=Object.entries(state.progress || {}).filter(([,p])=>!p.complete&&p.position>0).sort((a,b)=>b[1].updated-a[1].updated);
  if(continuing.length){const row=el('section');row.append(el('h2','Continue watching'));for(const [id,p] of continuing.slice(0,20)){const [type,...parts]=id.split(':');row.append(button(`${p.title} · ${Math.floor(p.position/60)} min`,()=>details({id:p.parentId || parts.join(':'),type,name:p.title},true,parts.join(':'))));}content.append(row);}

  if(!addons.length){const welcome=el('section','','connection-panel');welcome.append(el('h2','Welcome to your home cinema'),el('p','Your administrator needs to configure the global manifest.'),button('Your settings',()=>location.hash='account','primary'));content.append(welcome);}
  catalogues('',token);
}
document.querySelectorAll('[data-view]').forEach(b=>b.onclick=()=>location.hash=b.dataset.view);
document.querySelector('.close').onclick=()=>{dialog.close();if(location.hash.startsWith('#title/'))history.back();};dialog.addEventListener('close',()=>{dialog.querySelectorAll('video').forEach(v=>{v.pause();v.removeAttribute('src');v.load();});});
async function loadManifest(){const manifest=await api('/addon/manifest.json');addons=manifest?[{url:'/api/addon/manifest.json',manifest}]:[];}
try{if(await boot()){
 library=state.library || [];await loadManifest();
 document.querySelector('[data-view=collections]').hidden=!addons.some(a=>a.manifest.types.some(t=>t.toLowerCase().includes('collection')));
 for(const type of ['movie','series'])document.querySelector('[data-view='+ (type==='movie'?'movies':'series') +']').hidden=!addons.some(a=>a.manifest.types.includes(type));
 window.addEventListener('hashchange',async()=>{try{await refresh();library=state.library || [];await loadManifest();render();}catch(e){message(e.message,true);}});
 window.addEventListener('profilechanged',()=>{library=state.library||[];});
 window.addEventListener('playbackclosed',()=>{if(location.hash.startsWith('#title/'))history.replaceState(null,'','#home');render();});
 window.addEventListener('focus',async()=>{if(location.hash.startsWith('#title/'))return;try{await refresh();library=state.library || [];await loadManifest();if(!document.querySelector('.cinema'))render();}catch{}});
 render();
}}catch(error){if(document.visibilityState!=='hidden')message(error.message,true);}

function fallback(item){const n=el('div','◢','poster poster-fallback');n.append(el('span',(item.name||'Nuvio').slice(0,60)));return n;}
function navigate(item){location.hash='title/'+encodeURIComponent(item.type)+'/'+encodeURIComponent(item.id);}
