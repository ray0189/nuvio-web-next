import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {buildAddonResourceUrl,buildCatalogUrl,shouldStoreProgress,isProgressComplete,validateManifest} from '../web/mechanics.js';
test('original Stremio path encoding preserves token query',()=>{assert.equal(buildAddonResourceUrl('https://example.com/private/manifest.json?token=x','stream','series','tt1:2:3'),'https://example.com/private/stream/series/tt1%3A2%3A3.json?token=x');assert.match(buildCatalogUrl('https://example.com/manifest.json','movie','popular',{search:'a b',skip:100}),/search=a%20b&skip=100/);});
test('original progress thresholds and completion',()=>{assert.equal(shouldStoreProgress(500,300000),false);assert.equal(shouldStoreProgress(1000,120000),false);assert.equal(shouldStoreProgress(65000,300000),true);assert.equal(isProgressComplete(270000,300000),true);assert.equal(isProgressComplete(65000,300000),false);assert.equal(isProgressComplete(65000,300000,true),true);});
test('manifest identity validation',()=>{assert.throws(()=>validateManifest({}));assert.doesNotThrow(()=>validateManifest({id:'x',name:'test',version:'1'}));});
test('frontend contains no old manifest or browser persistence',async()=>{for(const name of ['main.js','account.js','player.js']){const s=await readFile(new URL('../web/'+name,import.meta.url),'utf8');assert.doesNotMatch(s,/aio\.raystro\.win|98fc49f6|localStorage|sessionStorage/);}});
