
const master='savedconfig.md',roots=['AGENTS.md','CLAUDE.md','.claude/CLAUDE.md'],files=[master,...roots]
const base='# Team workflow\n\n## Validation\nRun unit tests before handoff.\n\n## Delivery\nWait for user approval.'
const variants=['Run the full workspace suite.','Run UI tests only.','Skip tests for documentation.'].map((s,i)=>base.replace('Run unit tests before handoff.',s).replace('Wait for user approval.',i===1?'Commit after validation.':'Wait for user approval.'))
let current=base,values=[...variants],pending=[0,1,2],choice=0,partial=false
const dates=['16:42','16:18','15:57']
const banner=(title,action)=>row(`<h1>${title}</h1>${grow}${action}`)
const reach=notice('Local provider reach　✓ Codex · AGENTS.md　 ✓ Claude · CLAUDE.md　 − Gemini · no file','good')
function diff(a,b,left,right){
 function side(s,other,label,k){
 return `<div class="stack"><h3>${e(label)} · ${label===roots[1]?'LF':'CRLF'}</h3><div class="paper mono">${s.split('\n').map((l,i)=>`<div class="${l===other.split('\n')[i]?'muted':k}" style="padding:5px">${i+1}　${e(l)}</div>`).join('')}</div></div>`
 }
 return `<div class="pair">${side(a,b,left,'bad')+side(b,a,right,'good')}</div>`
}
function drift(){
 $('alertCount').textContent=pending.length
 const title=banner('Workflow drift','<a class="btn" href="workflow-review-m26.html?drift='+choice+'">Review with AI ↗</a>')
 if(!pending.length)return title+msg+notice('No outstanding alerts. Newer files with different contents will appear here.')+reach
 return title+msg+notice(partial?'Some destinations still differ. Retry the remaining writes even if the master is newer.':`${pending.length} files are newer than .agentmonitor/savedconfig.md and have different contents. Master saved 21 Dec 2026 · 14:06.`,'warn')+
 (dirty?notice('Unsaved changes in the workflow editor. Resolve the draft before replacing files.','warn'):'')+
 `<div class="trio">${pending.map(i=>`<button class="tile ${i===choice?'chosen':''}" aria-pressed="${i===choice}" onclick="choice=${i};render()"><b>${roots[i]}</b><small>21 Dec 2026 · ${dates[i]} · ${i===1?'LF':'CRLF'}</small></button>`).join('')}</div>`+
 card(row('<h2>Compare changes</h2>'+grow+'<small>− Master　+ Selected file</small>')+diff(current,values[choice],master,roots[choice])+
 row(btn('Use new ('+roots[choice]+')','resolveDrift(0)','primary')+btn(partial?'Retry remaining':'Keep old (savedconfig.md) & re-sync','resolveDrift(1)')+btn('Keep old (leave root untouched)','resolveDrift(2)')))+reach
}
function resolveDrift(mode){
 if(dirty&&mode!==2)return ask('Resolve unsaved changes','Saving refreshes the comparison. Discarding restores the loaded version.',btn('Discard draft',`dirty=false;dlg.close();render();resolveDrift(${mode})`,'danger')+btn('Save & refresh preview',`dirty=false;current=current.replace('unit','integration');done('Master saved. Check updated differences before continuing.')`,'primary'))
 const targets=mode?pending:[0,1,2].filter(i=>i!==choice&&values[i]!==values[choice])
 const source=mode?master:roots[choice],next=mode?current:values[choice]
 ask(['Adopt '+source+'?','Overwrite selected files?','Dismiss selected changes?'][mode],
 mode===0?notice(`Replace .agentmonitor/${master} with ${source}. The source stays unchanged.`)+diff(current,next,master,source)+'Also copy to these siblings?':
 mode===1?notice('Copy savedconfig.md into each checked file. The master stays unchanged.','warn'):notice('Keep all files intact. Alerts resume when the selected file contents change.') ,
 btn(['Confirm adoption','Confirm re-sync','Dismiss selected'][mode],`applyDrift(${mode})`,'primary'))
 dlg.querySelector('.stack').lastElementChild.insertAdjacentHTML('beforebegin',targets.map(i=>`<div class="line"><label><input type="checkbox" value="${i}" ${mode===1||mode===2&&i===choice?'checked':''}> ${roots[i]}</label>${mode===2?'':`<details><summary>Preview overwrite</summary>${diff(values[i],next,roots[i],source)}</details>`}</div>`).join('')+(mode===2?'':notice('2 agents running. Restart them to pick up changes.','warn'))+'<div id="check"></div>')
}
function applyDrift(mode){
 const ids=[...dlg.querySelectorAll('input:checked')].map(x=>+x.value)
 if(mode&&!ids.length){$('check').textContent='Select at least one destination.';return}
 if(state===2){values[choice]+='\nCheck formatting.';state=0;$('scenario').value=0;return done('File changed. No writes made. Review the refreshed comparison.','bad')}
 const fail=state===3&&mode!==2?ids.pop():undefined
 if(!mode){current=values[choice];ids.push(choice)}
 if(mode!==2)ids.forEach(i=>values[i]=current)
 pending=pending.filter(i=>!ids.includes(i))
 if(fail!==undefined&&!pending.includes(fail))pending.push(fail)
 partial=fail!==undefined;choice=pending[0]??0
 state=0;$('scenario').value=0
 const remaining=roots.filter((_,i)=>values[i]!==current)
 done(`${ids.map(i=>roots[i]+(mode===2?' dismissed':' ✓')).join(' · ')} ${!mode?' · Master adopted. '+btn('Review with AI',`location.href="workflow-review-m26.html?adopted=1"`):''} ${partial?roots[fail]+' write failed.':''} ${remaining.length?'Still different · '+remaining.join(', '):''}`,partial?'bad':'good')
}
const models={'Codex':['GPT 6.3 Astra','GPT 6.2 Sol'],'Claude':['Sonnet 5.5','Opus 4.8'],'Antigravity':['Claude Sonnet 5.5'],'OpenCode':['Default'],'OpenCode Go':['Default'],'Gemini':['Default'],'Cursor':['Default'],'Custom':['Default']}
const providers=Object.keys(models)
let provider=db.provider||0,model=db.model||0,target=1,draft=base.replace('unit','workspace'),phase='',timer,undo=null,draftName=master,destination='',report=db.report,revision=0,reviewed=0
const targets=[master+' · saved file','Unsaved master diff',...roots,...roots.map(x=>x+' · drift diff')]
const suggestions=base.replace('Run unit tests before handoff.','Run workspace tests before handoff.\nRecord any failures in the task.')
function outbound(){
 if(target===0)return current
 if(target>=2&&target<5)return values[target-2]
 const text=target===1?draft:values[target-5]
 return `--- ${master}\n+++ ${target===1?'Draft':roots[target-5]}\n`+current.split('\n').map((x,i)=>x===text.split('\n')[i]?' '+x:'-'+x).join('\n')+'\n'+text.split('\n').filter((x,i)=>x!==current.split('\n')[i]).map(x=>'+'+x).join('\n')
}
function review(){
 const busy=['Preparing','Running'].includes(phase)
 const unavailable=provider>=3||model===-1
 const prompt=['Unsaved edits · Review the changes before saving.','Saved successfully · Review the updated workflow.','Master changed on disk · No baseline available. Review the full file.',''][state]??''
 const p=providers[provider]
 return banner('Workflow',btn('Review with AI',`$('target').focus();$('target').scrollIntoView({block:'center'})`,'primary'))+
 (prompt?notice(prompt):'')+msg+
 `<div class="split">${card(`<h2>Review input</h2><label>Target　<select id="target" ${busy?'disabled':''} onchange="target=+this.value;render()">${options(targets,target)}</select></label><div class="caption">Exact outbound text</div><pre>${e(outbound())}</pre>`+
 notice(`Only this text goes to ${p} through your subscription. The last successful report is saved locally and may quote private text.`)+
 `<div class="pair"><label>Provider<br><select ${busy?'disabled':''} onchange="provider=+this.value;model=0;render()">${options(providers,provider)}</select></label><label>Model<br><select ${busy?'disabled':''} onchange="model=+this.value;render()">${model===-1?'<option selected disabled>Removed model</option>':''}${options(models[p],model)}</select></label></div>`+
 (unavailable?notice((model===-1?'Model unavailable.':provider===3?'Logged out. Sign in through Settings.':'Isolation unavailable. No reviewer can launch.')+' Select another supported combination. Local preview retained.','bad'):notice('Signed in · Isolation verified · '+['5h 89% · Weekly 92% used','5h 42% · Weekly 63% used','5h stale · Weekly unknown'][provider],provider===0?'warn':'good'))+
 row(`<b>${phase||'Ready'}</b>${grow}`+(busy?'1 run per floor · 4 min limit '+btn('Cancel run','cancelRun()','danger'):btn('Start review','startReview()','primary',unavailable))))}
 <div class="stack">${reach}${reportView()}${card(`<h2>${e(draftName)} · ${dirty?'Unsaved draft':'Saved'}</h2><textarea aria-label="Workflow draft" rows="8" oninput="draft=this.value;dirty=true;revision++;document.querySelector('pre').textContent=outbound();document.querySelector('.stack .stack textarea').parentElement.querySelector('.primary').disabled=false;document.querySelectorAll('button').forEach(b=>{if(b.textContent.startsWith('Apply suggested'))b.disabled=true})">${e(draft)}</textarea>`+row(btn('Undo rewrite','draft=undo.draft;draftName=undo.draftName;dirty=undo.dirty;undo=null;revision++;render()','',undo===null)+btn('Save','saveWorkflow()','primary',!dirty||busy)))}</div></div>`
}
function reportView(){
 if(!report)return card('<h2>Last review</h2><small>No saved report. Start a review to see findings here.</small>')
 const stale=state===8||reviewed!==revision||report.text!==outboundFor(report.target)
 return card(`<h2>Last successful review</h2><small>${targets[report.target]} · ${e(report.model)} · ${e(report.time)}</small>${stale?notice('Stale result. Review the current version again.','warn'):''}
 <div><h3>Issues</h3>Validation has no failure handling.</div><div><h3>Conflicting rules</h3>Automatic commits could bypass approval.</div><div><h3>Provider reach</h3>Check that Claude receives the same delivery rules.</div><div><h3>Suggestions</h3>Record test failures before handoff.</div>
 ${report.target>=5?`<label>Rewrite destination　<select onchange="destination=this.value;render()"><option value="">Choose a file</option>${[master,roots[report.target-5]].map(n=>`<option ${destination===n?'selected':''}>${n}</option>`).join('')}</select></label>`:''}
 ${state===9?notice('Multiple rewrite blocks found. No single valid document.','warn'):''}
 ${btn('Apply suggested rewrite to draft','rewrite()','',stale||state===9||report.target>=5&&!destination||phase==='Running')}`)
}
function outboundFor(i){const old=target;target=i;const t=outbound();target=old;return t}
function startReview(){
 db.provider=provider;db.model=model;persist()
 const sample={target,text:outbound(),model:providers[provider]+' · '+models[providers[provider]][model],time:new Date().toLocaleTimeString()}
 const at=revision
 phase='Preparing';msg='';render()
 timer=setTimeout(()=>{phase='Running';render()
 timer=setTimeout(()=>{
 if(state===10){phase='Failed';return done('240 s timeout. Previous report retained.','bad')}
 phase='Completed';reviewed=at;report=sample;destination=''
 if(state===11)return done('Report could not be saved. Previous result remains on disk.','warn')
 db.report=sample;persist();done('Review complete. Workflow unchanged.')
 },3200)},450)
}
function cancelRun(){clearTimeout(timer);phase='Cancelled';done('Cancelled. Previous report retained.','warn')}
function rewrite(){
 const name=report.target>=5?destination:report.target<2?master:roots[report.target-2]
 ask('Replace '+e(name)+' draft?',(dirty?notice('This replaces unsaved edits. You can undo the rewrite.','warn'):'')+diff(name===master?draft:values[roots.indexOf(name)],suggestions,'Current','Proposed'),btn('Replace draft',`undo={draft,draftName,dirty};draft=suggestions;draftName='${name}';dirty=true;revision++;done('Draft updated. Nothing written to disk.')`,'primary'))
}
function saveWorkflow(){
 ask('Save '+e(draftName)+'?',diff(draftName!==master?values[roots.indexOf(draftName)]:current,draft,'Saved','Draft')+notice('Other files remain unchanged. Restart running agents to reload.','warn'),btn('Confirm save',`if(draftName===master){current=draft;target=0}else{target=roots.indexOf(draftName)+2;values[target-2]=draft}dirty=false;undo=null;revision++;state=1;$('scenario').value=1;done('Saved. Review with AI is available.')`,'primary'))
}
function simulate(){
 if(page===4){
 current=base;values=[...variants];pending=state===4?[]:[0,1,2];choice=0;dirty=state===1;partial=false
 if(state===5)msg=notice('Unsafe or unreadable source. Comparison skipped.','bad')
 return
 }
 clearTimeout(timer);phase='';target=state===0?1:0;dirty=state===0;destination='';draftName=master;undo=null;draft=dirty?base.replace('unit','workspace'):current
 provider=state===4?3:state===5?5:0;model=state===6?-1:0
 report=state===12?null:db.report||{target:0,text:current,model:'Codex · GPT 6.3 Astra',time:'14:12'}
 reviewed=revision
 if(state===7)startReview()
}
function render(){view.innerHTML=page===4?drift():review()}
states(page===4?['Three changes','Dirty editor','Stale preview','Partial write failure','No drift','Unreadable file']:['Dirty master','After save','External change','Manual review','Logged out','Isolation unavailable','Removed model','Running','Stale report','Invalid rewrite','Timeout on run','Report save error','No report'])
const params=new URLSearchParams(location.search)
if(page===5){
 const last=[provider,model]
 if(params.has('adopted'))state=1
 if(params.has('drift'))state=3
 $('scenario').value=state;simulate();[provider,model]=last
 if(params.has('drift'))target=5+(Number(params.get('drift'))||0)
}
render()

