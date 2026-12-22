
const section=(title='Overview',desc='',item='')=>({title,desc,item})
const builtin='Executive Summary / Overview|Background & Context|Problem Statement|Goals & Success Criteria|Target Audience / Personas|Scope|User Stories & Functional Requirements|UX & Design Considerations|Technical Constraints & Non-Functional Requirements|Dependencies, Risks & Assumptions|Milestones / Phasing & Delivery Plan|Open Questions'.split('|').map(t=>section(t))
db.templates??=[{name:'Feature brief',parts:[section('Opportunity','Who needs this change?'),section('Scope'),section('Launch criteria')]},{name:'Experiment',parts:[section('Hypothesis'),section('Metrics')]}]
db.docs??=['Passkey sign-in','Recovery codes','Session history','Legacy sign-in'].map((title,i)=>({
 id:12-i,title,owner:['Mira','Tariq','Ari','Mira'][i],stage:['Active','Draft','Done','Archived'][i],mile:'M'+(8-i),links:5-i,
 parts:[section('Sign-in experience','Let returning members sign in without a password.'+(i?'':'\n![Sign-in prompt](assets/PRD-12/prompt.png)'),'Keep recovery options visible.'),section('Success criteria','Measure completed sign-ins.')],
 images:i?[]:[{key:'prompt.png',alt:'Sign-in prompt',bytes:382000,sample:true}]
}))
db.next??=13
const docs=db.docs,templates=db.templates
let doc=structuredClone(docs.find(d=>d.id===db.current)||docs[0]),index=0,source=0,selected=0,editing=null,caret=null,preview=false,query='',filter=0
function go(name){persist();location.href=`prd-${name}-m26.html`}
function openDoc(id){guard(()=>{db.current=id;go('editor')})}
const count=p=>p.length+' sections'
const outline=p=>p.map((s,i)=>`<div class="line"><b>${i+1}　${e(s.title)}</b><p>${e(s.desc)}</p>${s.item?'• '+e(s.item):''}</div>`).join('')||'<small>Start with an empty document.</small>'
const heading=(title,actions='')=>row(`<h1>${title}</h1>${grow}${actions}`)
const status=s=>`<span class="pill ${{Draft:'warn',Active:'note',Done:'good',Archived:'muted'}[s]}">${s}</span>`
const stages=['Draft','Active','Done','Archived']
function listRows(){
 return docs.filter(d=>state!==1&&(!filter||d.stage===stages[filter-1])&&`${d.title} PRD-${d.id} ${d.owner}`.toLowerCase().includes(query.toLowerCase())).map(d=>`<div class="bar line"><span class="mono muted">PRD-${d.id}</span><div class="grow"><h3>${e(d.title)}</h3><small>${e(d.owner)} · ${e(d.mile)} · ${d.links} linked tasks</small></div>${status(d.stage)}${btn('Open',`openDoc(${d.id})`)}${btn('Duplicate',`duplicate(${d.id})`)}${btn('Delete',`removeDoc(${d.id})`,'ghost')}</div>`).join('')||notice('No matching PRDs. Clear filters or create a new document.')
}
function list(){
 return heading('Product requirements',btn('Manage templates',"go('templates')")+btn('+ New PRD',"go('new')",'primary'))+msg+card(`<div class="bar"><div class="grow"><input placeholder="Search title, ID or owner" aria-label="Search" value="${e(query)}" oninput="query=this.value;$('results').innerHTML=listRows()"></div><select aria-label="Status" onchange="filter=+this.value;$('results').innerHTML=listRows()">${options(['All statuses',...stages],filter)}</select></div><div id="results" class="stack">${listRows()}</div>`)
}
function removeDoc(id){
 ask(`Delete PRD-${id}?`,'This also removes all its reference images. Independent copies will remain.',btn('Delete',`docs.splice(docs.findIndex(d=>d.id===${id}),1);persist();done(state===3?'Document deleted. Image cleanup failed. '+btn('Retry cleanup',&quot;done('Images removed')&quot;):'Document and images deleted',state===3?'bad':'good')`.replaceAll('&quot;','"'),'danger'))
}
function metadata(d){
 return ['title','owner','mile'].map((k,i)=>`<label>${['Title','Owner','Milestone'][i]}<input value="${e(d[k])}" oninput="doc.${k}=this.value;mark()"></label>`).join('')
}
function mark(){dirty=true;if($('saved'))$('saved').textContent='● Unsaved edits'}
function createView(){
 const t=state===1?null:templates[selected],parts=[builtin,[],t?.parts][source]
 return heading('New PRD',btn('Manage templates',"guard(()=>go('templates'))"))+msg+
 `<div class="trio">${['Built-in Template','Blank','Custom Template'].map((s,i)=>`<button class="tile ${source===i?'chosen':''}" onclick="source=${i};render()"><b>${s}</b><small>${['12 standard sections','Start from scratch',`${state===1?0:templates.length} saved across projects`][i]}</small></button>`).join('')}</div>`+
 `<div class="split">${card(`<h2>Document details</h2>${source===2&&t?`<select aria-label="Custom template" onchange="selected=+this.value;render()">${options(templates.map(t=>t.name+' · '+count(t.parts)),selected)}</select>`:''}${metadata(doc)}${row(status('Draft')+grow+btn('Cancel',"guard(()=>go('list'))")+btn('Create PRD','createDoc()','primary',!parts))}`)}
 ${card(`<h2>Preview ${parts?'· '+count(parts):''}</h2>${parts?outline(parts):notice('No custom templates yet. Choose Manage templates to add one.')}`)}</div>`
}
function createDoc(){
 if(!doc.title.trim())return ask('Title required','Enter a title to create this PRD.')
 if(state===2&&source===2)return conflict()
 docs.unshift({...doc,id:db.next++,stage:'Draft',links:0,images:[],parts:structuredClone([builtin,[],templates[selected]?.parts][source])})
 dirty=false;openDoc(docs[0].id)
}
function conflict(){ask('Template changed in another window','Refresh the catalog before continuing. Your local text stays here.',btn('Refresh','state=0;$("scenario").value=0;done("Catalog refreshed. Check the preview before continuing.")','primary'))}
function manage(){
 return heading('Manage templates',btn('New PRD',"guard(()=>go('new'))")+btn('+ Create template','editTemplate(-1)','primary'))+notice('Shared across all projects on this PC · 1 MiB per template')+msg+
 (editing?card(`<label>Template name<input id="name" value="${e(editing.name)}" oninput="editing.name=this.value;mark()"></label>${fields(editing.parts)}${row(grow+btn('Cancel','guard(()=>{editing=null;render()})')+btn('Review & save','reviewTemplate()','primary'))}`):
 (state===1||!templates.length?notice('No templates yet. Create one here or save a PRD as a template.'):templates.map((t,i)=>card(row(`<div class="grow"><h2>${e(t.name)}</h2><small>${count(t.parts)} · ${t.parts.map(x=>e(x.title)).join(' / ')}</small></div>`+btn('Edit',`editTemplate(${i})`)+btn('Rename',`rename(${i})`)+btn('Delete',`deleteTemplate(${i})`,'ghost')))).join('')))
}
function editTemplate(i){guard(()=>{index=0;editing={...structuredClone(templates[i]||{name:'',parts:[section()]}),i};render()})}
function rename(i){editing={...structuredClone(templates[i]),i};ask('Rename template',`<input aria-label="New name" value="${e(editing.name)}" oninput="editing.name=this.value">`,btn('Rename','saveTemplate()','primary'));dlg.onclose=()=>{editing=null;dlg.onclose=null}}
function deleteTemplate(i){ask('Delete '+e(templates[i].name)+'?','All projects lose access to this template. Existing documents remain unchanged.',btn('Delete template',`if(state===2)conflict();else{templates.splice(${i},1);persist();done("Template removed")}`,'danger'))}
function reviewTemplate(){
 let removed=0
 if(page===1){
  const parts=structuredClone(doc.parts)
  const labels=new Set()
  for(const s of parts)for(const k in s)s[k]=s[k].replace(/```[\s\S]*?```|`[^`]*`|!\[((?:\\.|[^\]])*)\](?:\([^)]*\)|\[([^\]]*)\])/g,(x,alt,id)=>{
   if(x.startsWith('`'))return x
   if(id!==undefined)labels.add((id||alt).toLowerCase())
   removed++;return ''
  })
  const remaining=JSON.stringify(parts).toLowerCase()
  for(const s of parts)for(const k in s)s[k]=s[k].replace(/```[\s\S]*?```|^ *\[([^\]]+)\]:.*$/gm,(x,id)=>id&&labels.has(id.toLowerCase())&&!remaining.includes(']['+id.toLowerCase()+']')?'':x)
  editing={name:doc.title+' brief',parts,i:-1}
 }
 ask('Review shared template',`${page===1?`<label>Template name<input value="${e(editing.name)}" oninput="editing.name=this.value"></label>${notice(`Removed ${removed} image references. Title header, ID, owner, dates and assets are excluded.`)}`:''}${notice('All remaining text will be visible across projects. Check for private details.','warn')}${outline(editing.parts)}<div id="problem"></div>`,btn('Save template','saveTemplate()','primary'))
}
function saveTemplate(){
 const {i,parts}=editing,name=editing.name.trim()
 if(page===3&&state===2)return conflict()
 if(!name||templates.some((t,j)=>j!==i&&t.name.toLowerCase()===name.toLowerCase())||new Blob([JSON.stringify(parts)]).size>1048576){
  if(!$('problem'))dlg.querySelector('.stack').prepend(Object.assign(document.createElement('div'),{id:'problem'}))
  $('problem').innerHTML=notice('Use a unique name and keep content under 1 MiB.','bad');return
 }
 templates[i<0?templates.length:i]={name,parts};editing=null;persist()
 if(page===3){dirty=false;state=0;$('scenario').value=0}
 done('Template saved across projects.')
}


function saveDoc(copy=false){
 if(state===2)return ask('Save conflict','The file changed on disk. Your draft is intact. No copy was created.',btn('Compare',`ask('Saved version and draft',outline(docs.find(d=>d.id===doc.id).parts)+outline(doc.parts))`))
 if(!doc.title.trim())return ask('Title required','Enter a title before saving.')
 docs[docs.findIndex(d=>d.id===doc.id)]=structuredClone(doc);persist();dirty=false
 if(copy)makeCopy(doc.id);else done('Saved PRD-'+doc.id)
}
function duplicate(id){
 const pending=page===1&&dirty
 ask(pending?'Which version should be duplicated?':`Duplicate PRD-${id}?`,notice('New Draft · fresh dates · same owner and milestone. All images are copied independently. Tasks and composer preferences stay with the original.')+(pending?'Copying the saved version keeps your current edits open.':''),pending?btn('Duplicate saved version',`makeCopy(${id})`)+btn('Save & duplicate','saveDoc(true)','primary'):btn('Duplicate',`makeCopy(${id})`,'primary'))
}
function makeCopy(id){
 if(page===0&&state===2||page===1&&state===3)return ask('Image copy failed','A source file is unavailable. No partial PRD was added.')
 const copy=structuredClone(docs.find(d=>d.id===id))
 copy.id=db.next++;copy.title='Copy of '+copy.title;copy.stage='Draft';copy.links=0
 for(const part of copy.parts)for(const k in part)part[k]=part[k].replaceAll(`assets/PRD-${id}/`,`assets/PRD-${copy.id}/`)
 docs.unshift(copy);persist()
 done(`Created PRD-${copy.id} · Draft · just now　${btn('Open copy',`openDoc(${copy.id})`)}`)
 if(dirty&&caret)$(caret.key)?.focus()
}
function partsNow(){return page===3?editing.parts:doc.parts}
function fields(parts){
 const s=parts[index]
 return row(parts.map((x,i)=>btn(`${i+1} · ${e(x.title)}`,`index=${i};caret=null;render()`,i===index?'chosen':'ghost')).join('')+btn('+ Section','partsNow().push(section("New section"));index=partsNow().length-1;caret=null;mark();render()'))+
 (s?['title','desc','item'].map((k,i)=>`<label>${['Section heading','Description','List item'][i]}<textarea rows="${i===1?5:1}" style="${i===1?'':'min-height:40px'}" id="${k}" oninput="partsNow()[index].${k}=this.value;mark()" ${i&&page===1?'onfocus="remember(this)" onkeyup="remember(this)" onselect="remember(this)" onclick="remember(this)" onblur="remember(this)"':''}>${e(s[k])}</textarea></label>`).join(''):'')
}
function remember(el){
 caret={key:el.id,start:el.selectionStart,end:el.selectionEnd}
 if($('target'))$('target').textContent=`${el.id==='desc'?'Description':'List item'} · character ${caret.start+1}`
 document.querySelectorAll('.insert').forEach(b=>b.disabled=false)
}
function art(a){return a.sample?`<svg viewBox="0 0 480 204" role="img" aria-label="${e(a.alt)}"><rect width="480" height="204" fill="#101b2b"/><rect x="74" y="19" width="332" height="166" rx="12" fill="#233349"/><g fill="none" stroke="#66dfcc" stroke-width="5"><circle cx="221" cy="55" r="12"/><path d="M233 55h36m-7 0v10m-10-10v7"/></g><text x="240" y="101" font-size="22" text-anchor="middle" fill="white">Welcome back</text><rect x="126" y="120" width="228" height="40" rx="7" fill="#66dfcc"/><text x="240" y="146" font-size="16" text-anchor="middle">Sign in with a passkey</text></svg>`:`<img src="${a.src}" alt="${e(a.alt)}">`}
function inline(text){
 return e(text).replace(/!\[((?:\\.|[^\]])*)\]\(([^)]*)\)/g,(_,alt,path)=>{
 const a=doc.images.find(x=>path===`assets/PRD-${doc.id}/${x.key}`)
 return a?art(a)+`<small>${alt}</small>`:notice('Missing or blocked image · '+alt,'warn')
 })
}
function gallery(){
 const total=doc.images.reduce((n,a)=>n+a.bytes,0)
 return card(`<h2>Reference images · ${doc.images.length}</h2><div class="drop stack"><input hidden type="file" id="upload" multiple accept="image/png,image/jpeg,image/gif,image/webp" onchange="addFiles(this.files)">${btn('Upload images',"$('upload').click()")}<small>Drop here or paste with Ctrl+V<br>PNG, JPG, WebP, GIF · 25 MB each</small><progress max="100000000" value="${total}" style="width:100%"></progress><small>${(total/1e6).toFixed(2)} / 100 MB used</small></div><small id="target">${caret&&!preview?(caret.key==='desc'?'Description':'List item')+' · character '+(caret.start+1):'Place the cursor in Description or List item to insert.'}</small>`+
 (doc.images.map((a,i)=>`<div class="line stack">${art(a)}<div><b>${e(a.alt)}</b><small>${a.key} · ${Math.ceil(a.bytes/1000)} KB</small></div>${row(btn('Insert reference',`insertImage(${i})`,'primary insert',!caret||preview)+btn('Open',`ask("Image preview",art(doc.images[${i}]))`)+btn('Rename alt',`altDialog(${i})`)+btn('Copy Markdown',`copyRef(${i})`)+btn('Delete',`deleteImage(${i})`,'ghost'))}</div>`).join('')||notice('No images yet. Upload a reference to use it in this PRD.')))
}
function ref(i){const a=doc.images[i];return `![${a.alt.replace(/[\\[\]]/g,'\\$&').replace(/[\r\n]/g,' ')}](assets/PRD-${doc.id}/${a.key})`}
function insertImage(i){
 const el=$(caret.key);el.setRangeText(ref(i),caret.start,caret.end,'end');el.oninput();el.focus();remember(el)
}
async function copyRef(i){try{await navigator.clipboard.writeText(ref(i));done('Markdown copied.')}catch{ask('Copy Markdown',`<textarea readonly>${e(ref(i))}</textarea>`)}}
function syncImages(){docs.find(d=>d.id===doc.id).images=structuredClone(doc.images);persist()}
function altDialog(i){ask('Rename alt text',`<input id="alt" value="${e(doc.images[i].alt)}">Existing inline descriptions stay unchanged.`,btn('Save',`doc.images[${i}].alt=$('alt').value;syncImages();done('Gallery default updated.')`,'primary'))}
function deleteImage(i){
 const path=`assets/PRD-${doc.id}/${doc.images[i].key}`
 const refs=d=>JSON.stringify(d.parts).split(path).length-1
 ask('Delete image?',notice(`${refs(doc)} references in editor · ${refs(docs.find(d=>d.id===doc.id))} saved. Existing references will show missing images.`,'warn'),btn('Delete image',`doc.images.splice(${i},1);syncImages();done("Image removed.")`,'danger'))
}
async function addFiles(files){
 const errors=[]
 for(const f of [...files]){
 const ext={'image/jpeg':'jpg','image/png':'png','image/webp':'webp','image/gif':'gif'}[f.type]
 try{
 if(!ext||f.size>25e6||f.size+doc.images.reduce((n,a)=>n+a.bytes,0)>1e8)throw Error('Check type and size limits')
 const bitmap=await createImageBitmap(f),c=document.createElement('canvas')
 if(Math.max(bitmap.width,bitmap.height)>8192||bitmap.width*bitmap.height>16e6)throw Error('Image exceeds decode limits')
 c.width=Math.min(480,bitmap.width);c.height=Math.min(480,Math.max(1,c.width*bitmap.height/bitmap.width))
 c.getContext('2d').drawImage(bitmap,0,0,c.width,c.height);bitmap.close()
 doc.images.push({key:`ref-${Date.now()}.${ext}`,bytes:f.size,alt:f.name,src:c.toDataURL('image/jpeg',.7)})
 try{syncImages()}catch{doc.images.pop();docs.find(d=>d.id===doc.id).images=structuredClone(doc.images);throw Error('Demo storage full')}
 }catch(err){errors.push(e(f.name)+' · '+e(err.message))}
 }
 done(errors.join('<br>')||'Added to gallery · local demo thumbnails only.',errors.length?'bad':'good')
}
function editor(){
 if(!doc)return notice('No documents yet. '+btn('New PRD',"go('new')"))
 return heading(`PRD-${doc.id} · ${e(doc.title)}`,status(doc.stage))+row(`<span id="saved" class="muted grow">${dirty?'● Unsaved edits':'Saved'}</span>`+btn('Save current PRD as template','reviewTemplate()')+btn('Duplicate',`duplicate(${doc.id})`)+btn(preview?'Edit':'Preview','preview=!preview;render()')+btn('Save','saveDoc()','primary'))+msg+
 `<div class="split">${card(preview?doc.parts.map(s=>`<h2>${e(s.title)}</h2><div class="paper">${inline(s.desc)}\n${s.item?'• '+inline(s.item):''}</div>`).join('')||'No sections':`<details><summary>Document details · ${e(doc.owner)} · ${e(doc.mile)}</summary>${metadata(doc)}</details>${fields(doc.parts)}`)}${gallery()}</div>`
}
function simulate(){
 if(page===2){source=state?2:0;return}
 if(page!==1||!doc)return
 doc=structuredClone(docs.find(d=>d.id===doc.id));dirty=false;caret=null;index=0;preview=state===5
 if(state===1||state===2){doc.parts[0]??=section();doc.parts[0].desc+='\nOffer a second device.';dirty=true}
 if(state===4)doc.images=[]
 if(state===5){doc.parts[0]??=section();doc.parts[0].desc+='\n![Old flow](assets/PRD-99/old.png)'}
 if(state===6)msg=notice('Skipped poster.png (26 MB), cover.gif (100 MB total exceeded) and invalid.jpg (decode failed).','bad')
}
function render(){view.innerHTML=[list,editor,createView,manage][page]()}
if(page===2)doc={title:'',owner:'',mile:''}
if(page===1&&doc){
 document.ondragover=ev=>{ev.preventDefault();document.body.classList.add('drag')}
 document.ondragleave=()=>document.body.classList.remove('drag')
 document.ondrop=ev=>{ev.preventDefault();document.ondragleave();if(!dlg.open)addFiles(ev.dataTransfer.files)}
 document.onpaste=ev=>{if(!dlg.open&&ev.clipboardData.files.length){ev.preventDefault();addFiles(ev.clipboardData.files)}}
}
states([['Library','Empty','Copy failure','Cleanup failure'],['Saved','Dirty draft','Save conflict','Copy failure','Empty gallery','Missing image','Upload errors'],['New document','Empty catalog','Stale template'],['Global catalog','Empty catalog','Edit conflict']][page])
render()

