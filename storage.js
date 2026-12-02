// Device-local project snapshots. Current and previous always commit together.
const DATABASE='opensourcecam-workspace',STORE='snapshots';
let connection=null,writes=Promise.resolve();
// This tab may replace only the current snapshot it originally loaded or last
// committed. Old rows lack a revision, so compare their original full value.
let baseCurrent;
function reference(row){
 if(row===undefined)return null;
 if(!row||typeof row.data!=='string')throw Error('Saved workspace record is damaged.');
 return typeof row.revision==='string'?{revision:row.revision}:{data:row.data,savedAt:row.savedAt};
}
function sameReference(a,b){
 if(a==null||b==null)return a===b;
 return a.revision===b.revision&&a.data===b.data&&a.savedAt===b.savedAt;
}
function snapshot(data){
 const revision=Array.from(crypto.getRandomValues(new Uint32Array(4)),x=>x.toString(16).padStart(8,'0')).join('');
 return {data,savedAt:Date.now(),revision};
}
function conflict(){
 const error=Error('Another tab changed the autosave. Download this project before reloading.');
 error.name='WorkspaceConflictError';
 return error;
}
function database(){
 if(!connection)connection=new Promise((resolve,reject)=>{
  const request=indexedDB.open(DATABASE,1);let blocked=false;
  request.onupgradeneeded=()=>request.result.createObjectStore(STORE);
  request.onerror=()=>{connection=null;reject(request.error)};
  request.onblocked=()=>{blocked=true;connection=null;reject(Error('Workspace storage is blocked by another tab. Close the other tab and retry.'))};
  request.onsuccess=()=>{const db=request.result;if(blocked){db.close();return}db.onversionchange=()=>{db.close();connection=null};resolve(db)};
 }).catch(error=>{connection=null;throw error});
 return connection;
}
async function transaction(mode,action){
 const db=await database();return new Promise((resolve,reject)=>{
  const tx=db.transaction(STORE,mode);let value,failure;
  const abort=error=>{failure=error;tx.abort()};
  tx.oncomplete=()=>resolve(value);tx.onabort=()=>reject(failure||tx.error||Error('Workspace save was interrupted.'));
  try{action(tx.objectStore(STORE),result=>{value=result},abort)}catch(error){abort(error)}
 });
}
async function readRecord(key){
 await writes;return transaction('readonly',(store,set,abort)=>{
  const request=store.get(key);request.onsuccess=()=>{try{reference(request.result);set(request.result)}catch(error){abort(error)}};
 });
}
export async function readSnapshot(key='current'){return (await readRecord(key))?.data??null}
function legacy(key){try{return localStorage.getItem(key)}catch{return null}}
export async function loadWorkspace(){
 try{
  const current=await readRecord('current');baseCurrent=reference(current);
  if(current!==undefined)return{data:current.data,error:null};
  const old=legacy('oc-project'),previous=legacy('oc-backup');if(old===null&&previous===null)return{data:null,error:null};
  let migratedPrevious=false;
  const record=await transaction('readwrite',(store,set,abort)=>{
   const request=store.get('current');request.onsuccess=()=>{try{
    if(request.result!==undefined){reference(request.result);set(request.result);return}
    const migrated=old===null?undefined:snapshot(old);
    if(migrated)store.put(migrated,'current');
    if(previous!==null){const backup=store.get('previous');backup.onsuccess=()=>{try{if(!backup.result)store.put(snapshot(previous),'previous');migratedPrevious=!backup.result||backup.result.data===previous}catch(error){abort(error)}}}
    set(migrated);
   }catch(error){abort(error)}};
  });
  baseCurrent=reference(record);
  const data=record?.data??null;
  // Remove legacy text only after its IndexedDB transaction has committed.
  if(data===old)try{if(legacy('oc-project')===old)localStorage.removeItem('oc-project');if(migratedPrevious&&legacy('oc-backup')===previous)localStorage.removeItem('oc-backup')}catch{}
  return{data,error:null};
 }catch(error){return{data:legacy('oc-project'),error}}
}
export function saveWorkspace(data){
 if(typeof data!=='string')return Promise.reject(Error('Workspace snapshot must be serialized JSON.'));
 const saved=writes.then(()=>transaction('readwrite',(store,set,abort)=>{
  const request=store.get('current');request.onsuccess=()=>{try{
   const previous=request.result,current=reference(previous);
   if(!sameReference(baseCurrent??null,current)){abort(conflict());return}
   if(previous?.data===data){set(current);return}
   const next=snapshot(data);
   if(previous)store.put(previous,'previous');
   store.put(next,'current');
   set(reference(next));
  }catch(error){abort(error)}};
 })).then(next=>{baseCurrent=next});
 writes=saved.catch(()=>{});return saved;
}
