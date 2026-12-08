const language=v=>({eng:'en',fra:'fr',fre:'fr',deu:'de',ger:'de',spa:'es',hin:'hi',urd:'ur'})[v]||v;
import {unifiedPlayer} from './engine.js';
import {api, state, patch} from './account.js';
const playable=url=>/^https:\/\//.test(url || '') || /^\/api\/media\/[a-f0-9]+(?:\.vtt)?$/.test(url || '');
import { shouldStoreProgress, isProgressComplete } from './mechanics.js';
const clock = value => { const s = Math.max(0, Math.floor(value || 0)); return `${Math.floor(s / 3600) ? Math.floor(s / 3600) + ':' : ''}${String(Math.floor(s / 60) % 60).padStart(2,'0')}:${String(s % 60).padStart(2,'0')}`; };
let closeCurrent;
export function closePlayer() { closeCurrent?.(); }
export function openPlayer({url, title, id, parentId, subtitles = [], versions = []}) {
  closePlayer();
  const overlay = document.createElement('dialog'); overlay.className = 'cinema'; overlay.setAttribute('aria-label', `${title} player`);
  overlay.innerHTML = `<div class="cinema-header"><div><span class="eyebrow">NOW WATCHING</span><h2></h2></div><button class="player-close" aria-label="Close player">×</button></div><div class="screen"><video playsinline autoplay preload="metadata"></video></div><div class="player-status" role="status" aria-live="polite"></div><div class="player-controls"><div class="timeline"><span class="elapsed">00:00</span><input class="seek" type="range" min="0" max="1000" value="0" aria-label="Seek playback"><span class="duration">00:00</span></div><div class="player-tools"><button data-action="back" aria-label="Rewind 10 seconds">↶ 10s</button><button data-action="play">Play</button><button data-action="forward" aria-label="Forward 10 seconds">10s ↷</button><button data-action="mute" aria-label="Mute audio">Volume</button><input class="volume" type="range" min="0" max="1" step="0.05" value="1" aria-label="Volume"><label>Speed <select aria-label="Playback speed"><option value="0.5">0.5×</option><option value="0.75">0.75×</option><option value="1" selected>1×</option><option value="1.25">1.25×</option><option value="1.5">1.5×</option><option value="2">2×</option></select></label><button data-action="captions" aria-label="Toggle subtitles">CC</button><button data-action="versions" aria-label="Player settings" aria-expanded="false" aria-controls="player-settings">⚙ Settings</button><button data-action="pip">Picture in picture</button><button data-action="fullscreen">Fullscreen</button></div><p class="player-hint">Space: play / pause · ← →: skip 10s · M: mute · F: fullscreen</p></div>`;
  overlay.querySelector('h2').textContent = title;
  const native = overlay.querySelector('video'), video=unifiedPlayer(native,overlay.querySelector('.screen')), status = overlay.querySelector('.player-status'), tools = overlay.querySelector('.player-tools');
  const key = `nuvio-progress:${id}`, playButton = tools.querySelector('[data-action="play"]');
  let saved = 0, lastSave = 0, disposed = false, hideTimer;
  const seekBar = overlay.querySelector('.seek');
  const updateTimeline = () => {
    const duration = Number.isFinite(video.duration) ? video.duration : 0;
    seekBar.disabled = !duration;
    seekBar.value = duration ? video.currentTime / duration * 1000 : 0;
    seekBar.style.setProperty('--progress', `${Number(seekBar.value)/10}%`);
    overlay.querySelector('.elapsed').textContent = clock(video.currentTime);
    overlay.querySelector('.duration').textContent = clock(duration);
  };
  seekBar.oninput = () => { if(Number.isFinite(video.duration)) video.currentTime = Number(seekBar.value) / 1000 * video.duration; updateTimeline(); };
  const volume = overlay.querySelector('.volume'), mute = tools.querySelector('[data-action="mute"]');
  volume.oninput = () => { video.volume = Number(volume.value); video.muted = false; };
  mute.onclick = () => { video.muted = !video.muted; if(!video.muted && video.volume === 0) video.volume = 1; };
  video.addEventListener('volumechange', () => { volume.value = video.muted ? 0 : video.volume; mute.textContent = video.muted || !video.volume ? 'Unmute' : 'Volume'; mute.setAttribute('aria-label', video.muted ? 'Unmute audio' : 'Mute audio'); });
  const reveal = () => { clearTimeout(hideTimer); overlay.classList.remove('controls-hidden'); if(!video.paused) hideTimer = setTimeout(() => { if(!overlay.querySelector('.player-controls:focus-within, .cinema-header:focus-within') && drawer.hidden) overlay.classList.add('controls-hidden'); }, 3000); };
  overlay.addEventListener('pointermove', reveal);
  overlay.addEventListener('keydown', reveal);
  video.onclick = togglePlayback;
  function togglePlayback() { reveal(); video.paused ? play() : video.pause(); }
  video.addEventListener('timeupdate', updateTimeline);
  video.addEventListener('loadedmetadata', updateTimeline);
  saved=state.progress?.[id]?.complete?0:state.progress?.[id]?.position || 0;
  const say = text => { status.textContent = text; };
  const persist = () => {
    if(!Number.isFinite(video.duration) || !shouldStoreProgress(video.currentTime*1000,video.duration*1000))return;
    const progress={id,title,parentId,updated:Math.floor(Date.now()/1000),position:video.currentTime,duration:video.duration,complete:isProgressComplete(video.currentTime*1000,video.duration*1000,video.ended)};
    state.progress ||= {};state.progress[id]=progress;
    patch({progress}).catch(()=>say('Could not save progress. Check your connection.'));
  };
  const heartbeat=()=>api('/playback','POST',{active:!video.paused&&!disposed,title}).catch(()=>{});
  const heartbeatTimer=setInterval(heartbeat,15000);
  const play = async () => { try { await video.play(); } catch { if(!disposed && !video.error) say('Ready to watch. Press Play to begin.'); } };
  const toggle = () => video.paused ? play() : video.pause();
  const seek = delta => { if(Number.isFinite(video.duration)) video.currentTime = Math.max(0, Math.min(video.duration, video.currentTime + delta)); };
  const fullscreen = async () => { try { if(document.fullscreenElement) await document.exitFullscreen(); else if(overlay.requestFullscreen) await overlay.requestFullscreen(); else say('Use the video controls to enter fullscreen on this device.'); } catch { say('Fullscreen is unavailable. You can still use the video controls.'); } };
  closeCurrent = () => { if(disposed)return; clearTimeout(hideTimer); clearInterval(heartbeatTimer); persist(); disposed = true; api('/playback','POST',{active:false}).catch(()=>{}); video.pause(); video.removeAttribute('src'); video.load(); video.destroy(); overlay.close(); overlay.remove(); closeCurrent = null; window.dispatchEvent(new Event('playbackclosed')); };
  overlay.querySelector('.player-close').onclick = closePlayer;
  overlay.addEventListener('cancel', e => { e.preventDefault(); closePlayer(); });
  overlay.addEventListener('keydown', e => {
    if(e.target.closest('button, input, select') || e.target === video) return;
    const action = { ' ': toggle, ArrowLeft: () => seek(-10), ArrowRight: () => seek(10), m: () => { video.muted = !video.muted; }, f: fullscreen }[e.key];
    if(action) { e.preventDefault(); action(); }
  });
  tools.querySelector('[data-action="back"]').onclick = () => seek(-10);
  tools.querySelector('[data-action="forward"]').onclick = () => seek(10);
  playButton.onclick = toggle;
  tools.querySelector('select').onchange = e => { video.playbackRate = Number(e.target.value); };
  tools.querySelector('[data-action="fullscreen"]').onclick = fullscreen;
  const drawer=document.createElement('section');drawer.className='versions-drawer';drawer.hidden=true;drawer.id='player-settings';drawer.setAttribute('aria-label','Player settings');
  const heading=document.createElement('h3');heading.textContent='Settings';drawer.append(heading);const diagnostics=document.createElement('p');diagnostics.className='playback-diagnostics';diagnostics.textContent=video.engineMode;video.addEventListener('enginechange',()=>diagnostics.textContent=video.engineMode);drawer.append(diagnostics);const compatibility=document.createElement('button');compatibility.textContent='Try compatibility decoding';compatibility.onclick=async()=>{compatibility.disabled=true;try{persist();await video.useCompatibility();}catch{say('Compatibility decoding could not start. Check source CORS/range support or select another source.');}finally{compatibility.disabled=false;}};drawer.append(compatibility);
  const audioLabel=document.createElement('label');audioLabel.className='audio-settings';audioLabel.textContent='Audio track';
  const audioSelect=document.createElement('select');audioSelect.setAttribute('aria-label','Audio track');audioLabel.append(audioSelect);drawer.append(audioLabel);
  const audioHelp=document.createElement('p');audioHelp.className='audio-help';drawer.append(audioHelp);
  const syncAudio=()=>{const tracks=Array.from(video.audioTracks || []);audioSelect.replaceChildren();for(const [i,track] of tracks.entries()){const option=document.createElement('option');option.value=i;option.textContent=track.label || track.language || `Track ${i+1}`;option.selected=track.enabled;audioSelect.append(option);}audioSelect.disabled=!tracks.length;if(!tracks.length){const option=document.createElement('option');option.textContent='Default audio';audioSelect.append(option);}audioHelp.textContent='No sound? Check volume and mute, or try another source below. Some streams use audio formats this browser cannot decode.';};
  audioSelect.onchange=()=>{Array.from(video.audioTracks || []).forEach((track,i)=>track.enabled=i===Number(audioSelect.value));video.muted=false;if(!video.volume)video.volume=1;};
  video.addEventListener('loadedmetadata',()=>{syncAudio();const preferred=state.preferences?.audioLanguage;if(preferred){const tracks=Array.from(video.audioTracks||[]);const chosen=tracks.findIndex(t=>language(t.language)===language(preferred));if(chosen>=0)tracks.forEach((t,i)=>t.enabled=i===chosen);}});video.audioTracks?.addEventListener('addtrack',syncAudio);
  const sourceHeading=document.createElement('h4');sourceHeading.textContent='Sources';drawer.append(sourceHeading);
  const toolbar=document.createElement('div');toolbar.className='versions-toolbar';
  const filter=document.createElement('input');filter.placeholder=`Filter ${versions.length} versions`;filter.setAttribute('aria-label','Filter versions');
  const dismiss=document.createElement('button');dismiss.textContent='×';dismiss.setAttribute('aria-label','Close versions');dismiss.onclick=()=>{drawer.hidden=true;settings.setAttribute('aria-expanded','false');settings.focus();};
  const rows=document.createElement('div');rows.className='version-rows';toolbar.append(filter,dismiss);drawer.append(toolbar,rows);overlay.append(drawer);
  const renderVersions=()=>{rows.replaceChildren();for(const source of versions.filter(s=>`${s.name || ''} ${s.description || s.title || ''}`.toLowerCase().includes(filter.value.toLowerCase()))) {
    const row=document.createElement('button');row.className='version-card';
    if(source.url&&new URL(source.url,location.href).href===video.src){const badge=document.createElement('span');badge.className='playing-badge';badge.textContent='Playing';row.append(badge);}
    const name=document.createElement('strong');name.textContent=source.name || 'Stream';const description=document.createElement('p');description.textContent=source.description || source.title || '';row.append(name,description);
    row.onclick=()=>{if(source.url && playable(source.url)){persist();saved=video.currentTime;setSubtitles(source.subtitles || []);video.src=source.url;video.load();play();drawer.hidden=true;settings.setAttribute('aria-expanded','false');renderVersions();}else if(source.externalUrl && /^https?:\/\//.test(source.externalUrl)){window.open(source.externalUrl,'_blank','noopener,noreferrer');}else say('This version requires an external torrent player.');};rows.append(row);
  }if(!rows.children.length){const empty=document.createElement('p');empty.textContent='No matching versions';rows.append(empty);}};
  const settings=tools.querySelector('[data-action="versions"]');
  filter.oninput=renderVersions;settings.onclick=()=>{drawer.hidden=!drawer.hidden;settings.setAttribute('aria-expanded',String(!drawer.hidden));syncAudio();syncSubtitles();renderVersions();reveal();if(!drawer.hidden)filter.focus();};
  const captions = tools.querySelector('[data-action="captions"]');
  const subLabel=document.createElement('label');subLabel.className='audio-settings';subLabel.textContent='Subtitles';const subSelect=document.createElement('select');subSelect.setAttribute('aria-label','Subtitle track');subLabel.append(subSelect);drawer.append(subLabel);const syncSubtitles=()=>{const tracks=Array.from(video.textTracks||[]);captions.hidden=!tracks.length;subSelect.replaceChildren();const off=document.createElement('option');off.value='-1';off.textContent='Off';subSelect.append(off);tracks.forEach((t,i)=>{const o=document.createElement('option');o.value=i;o.textContent=t.label||t.language||`Subtitle ${i+1}`;subSelect.append(o);});subSelect.value=String(tracks.findIndex(t=>t.mode==='showing'));};subSelect.onchange=()=>{Array.from(video.textTracks||[]).forEach((t,i)=>t.mode=i===Number(subSelect.value)?'showing':'disabled');syncSubtitles();};video.addEventListener('loadedmetadata',syncSubtitles);video.addEventListener('trackschanged',syncSubtitles);video.textTracks?.addEventListener?.('addtrack',syncSubtitles);

  captions.hidden = !subtitles.length;
  captions.onclick = () => { const tracks = [...video.textTracks]; const preferred=Math.max(0,tracks.findIndex(t=>language(t.language)===language(state.preferences?.language))); const active = tracks.some(t => t.mode === 'showing'); tracks.forEach((t, i) => t.mode = !active && i === preferred ? 'showing' : 'disabled'); captions.setAttribute('aria-pressed', String(!active));syncSubtitles(); };
  const pip = tools.querySelector('[data-action="pip"]'); pip.hidden = !document.pictureInPictureEnabled;
  pip.onclick = async () => { try { if(document.pictureInPictureElement) await document.exitPictureInPicture(); else await video.requestPictureInPicture(); } catch { say('Picture in picture is unavailable for this browser or renderer. Fullscreen remains available.'); } };
  function setSubtitles(subtitles) {
  video.querySelectorAll('track').forEach(track=>track.remove());captions.hidden=!subtitles.length;captions.setAttribute('aria-pressed','false');
  for(const subtitle of subtitles) {
    if(!playable(subtitle.url)) continue;
    const track = document.createElement('track'); track.kind = 'subtitles'; track.src = subtitle.url; track.label = subtitle.lang || 'Subtitles'; if(/^[a-z]{2,3}$/.test(subtitle.lang || '')) track.srclang = subtitle.lang; video.append(track);
  }
  }
  setSubtitles(subtitles);
  video.addEventListener('loadedmetadata', () => {
    if(Number.isFinite(video.duration) && shouldStoreProgress(saved * 1000, video.duration * 1000) && !isProgressComplete(saved * 1000, video.duration * 1000)) {
      video.currentTime = saved;
    }
    saved = 0;
  });
  video.addEventListener('play', () => { heartbeat(); playButton.textContent = 'Ⅱ'; playButton.setAttribute('aria-label','Pause'); reveal(); });
  video.addEventListener('pause', () => { heartbeat(); playButton.textContent = '▶'; playButton.setAttribute('aria-label','Play'); reveal(); persist(); });
  video.addEventListener('playing', () => say(''));
  video.addEventListener('waiting', () => say('Buffering…'));
  video.addEventListener('timeupdate', () => { if(Date.now() - lastSave > 5000) { persist(); lastSave = Date.now(); } });
  video.addEventListener('ended', () => { persist(); say('Playback finished'); });
  video.addEventListener('error', () => {
    if(disposed)return;
    say(video.error?.message || 'This stream could not play. Retry, choose another source, or open the stream externally.');
    const retry = document.createElement('button'); retry.textContent = 'Retry'; retry.onclick = () => { say('Loading stream…'); video.load(); play(); };
    const link = document.createElement('a'); link.textContent = 'Open stream ↗'; link.href = video.currentSrc || url; link.target = '_blank'; link.rel = 'noopener noreferrer'; status.append(retry, link);
  });
  video.playbackRate=state.preferences?.speed||1;tools.querySelector('select').value=String(video.playbackRate);
  document.body.append(overlay); overlay.showModal(); overlay.querySelector('.player-close').focus(); say('Loading stream…'); video.muted=false;video.volume=1;video.src = url;video.load();play();
}
