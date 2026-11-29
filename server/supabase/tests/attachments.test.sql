begin;
create extension if not exists pgtap with schema extensions;
set local search_path=public,extensions;
select plan(36);
select is(sync.clipboard_quota(),1073741824::bigint,'account quota is 1 GiB');
-- Scale only this rollback-only transaction, never the real bucket contents.
create or replace function sync.clipboard_quota() returns bigint language sql immutable set search_path='' as $$select 12::bigint$$;
insert into auth.users(id) values ('a0000000-0000-4000-8000-000000000001'),('b0000000-0000-4000-8000-000000000001');
create function pg_temp.clip(n int) returns text language sql as $$select 'clipboard-00000000-0000-4000-8000-'||lpad(n::text,12,'0')$$;
create function pg_temp.files(n int,sizes int[],pinned boolean default false) returns jsonb language sql as $$
  select jsonb_build_object('copiedAt',n,'pinned',pinned,'text',null,'image',null,'files',jsonb_agg(
    jsonb_build_object('name','note.txt','bytes',size,'digest',repeat(lpad(to_hex(i),2,'0'),32)) order by i)) from unnest(sizes) with ordinality f(size,i);
$$;
create function pg_temp.body(n int) returns jsonb language sql as $$select v->'body' from jsonb_array_elements(workspace_page('clipboard',0)) v where v#>>'{key,0}'=pg_temp.clip(n)$$;
create function pg_temp.edit(n int,body jsonb,expected bigint default 0) returns jsonb language sql as $$
  select workspace_commit('clipboard',jsonb_build_array(jsonb_build_object('key',array[pg_temp.clip(n)],'body',body,'expected',expected)))$$;
create function pg_temp.stage(n int,b jsonb,born timestamptz default now()) returns void language plpgsql as $$
begin
  if workspace_prepare_clip(pg_temp.clip(n),b)<>'ready' then raise exception 'unexpected admission'; end if;
  insert into storage.objects(bucket_id,name,metadata,created_at)
    select 'workspace-clipboard',auth.uid()::text||'/'||pg_temp.clip(n)||'/file-'||(i-1)||'-'||(f->>'digest'),
      jsonb_build_object('size',f->'bytes','mimetype','application/octet-stream'),born from jsonb_array_elements(b->'files') with ordinality x(f,i);
  if b->>'image' is not null then insert into storage.objects(bucket_id,name,metadata) values('workspace-clipboard',
    auth.uid()::text||'/'||pg_temp.clip(n)||'/'||(b#>>'{image,digest}'), jsonb_build_object('size',b#>'{image,bytes}','mimetype',b#>'{image,mime}')); end if;
end$$;
create function pg_temp.put(n int,b jsonb) returns jsonb language plpgsql as $$begin perform pg_temp.stage(n,b); return pg_temp.edit(n,b); end$$;
set local role anon;
select throws_ok($$select workspace_prepare_clip(pg_temp.clip(1),'{}')$$,'42501',null,'anonymous users cannot reserve storage');
set local role authenticated;
set local request.jwt.claim.sub='b0000000-0000-4000-8000-000000000001';
select is(pg_temp.put(2,pg_temp.files(2,array[12])),'[1]'::jsonb,'another account can use its entire allowance');
set local request.jwt.claim.sub='a0000000-0000-4000-8000-000000000001';
select is(pg_temp.edit(1,'{"copiedAt":1,"pinned":false,"text":"keep","image":null}'),'[1]'::jsonb,'pure text is not attachment space');
select is(pg_temp.put(2,pg_temp.files(2,array[4],true)),'[2]'::jsonb,'pinned attachment');
select is(pg_temp.put(3,jsonb_build_object('copiedAt',3,'pinned',false,'text',null,'image',jsonb_build_object(
  'bytes',2,'digest',repeat('a',64),'width',1,'height',1,'mime','image/png'))),'[3]'::jsonb,'image shares the same quota');
select is(pg_temp.put(4,pg_temp.files(4,array[3])),'[4]'::jsonb,'first unpinned file');
select is(pg_temp.put(5,pg_temp.files(5,array[3])),'[5]'::jsonb,'exactly full does not evict');
select is(workspace_retired_images(),'[]'::jsonb,'nothing queued for physical deletion at exact boundary');
select is(workspace_prepare_clip(pg_temp.clip(6),pg_temp.files(6,array[2,2])),'ready','requesting space alone does not evict');
select throws_ok($$select pg_temp.edit(6,pg_temp.files(6,array[2,2]))$$,'22023','Clipboard attachment has not been uploaded','incomplete transfer cannot evict');
select is(pg_temp.body(4),pg_temp.files(4,array[3]),'old file survived failed commit');
select is(pg_temp.put(6,pg_temp.files(6,array[2,2])),'[8]'::jsonb,'two oldest nonfavorites evicted with separate revisions');
select is(pg_temp.body(3),'{"evicted":true}'::jsonb,'old image retired without requesting a device delete');
select is(pg_temp.body(4),'{"evicted":true}'::jsonb,'old file retired');
select is(pg_temp.body(5),pg_temp.files(5,array[3]),'stop as soon as enough has been freed');
select is(pg_temp.body(6),pg_temp.files(6,array[2,2]),'all filenames (even duplicates) and their order round trip');
select ok(pg_temp.body(2)->>'pinned'='true' and pg_temp.body(1)->>'text'='keep','favorites and text preserved');
select is(jsonb_array_length(workspace_retired_images()),2,'both file and image are queued for actual Storage deletion');
select is(workspace_prepare_clip(pg_temp.clip(9),pg_temp.files(1,array[3])),'quota','old offline backfill does not displace newer entries');
select throws_ok($$select workspace_prepare_clip(pg_temp.clip(9),pg_temp.files(9,array[10485761]))$$,'22023',null,'single over 10 MiB rejected before cleanup');
select throws_ok($$select workspace_prepare_clip(pg_temp.clip(9),jsonb_set(pg_temp.files(9,array[1]),'{files,0,name}','"../private.txt"'))$$,'22023',null,'paths are not accepted as filenames');
select pg_temp.stage(7,pg_temp.files(7,array[5]));
select is(pg_temp.edit(6,pg_temp.files(6,array[2,2],true),8),'[9]'::jsonb,'another device pins between admission and commit');
select is(pg_temp.edit(7,pg_temp.files(7,array[5])),'[-1]'::jsonb,'partial reclamation is not enough; entire commit declined');
select ok(pg_temp.body(5)=pg_temp.files(5,array[3]) and pg_temp.body(6)->>'pinned'='true' and pg_temp.body(7) is null,'neither the remaining victim nor the newly pinned item was lost');
select is(jsonb_array_length(workspace_retired_images()),3,'abandoned new bytes can also be deleted after late rejection');
select ok(workspace_overview('10000000-0000-4000-8000-000000000001','Test','Linux','1',true)->'usage' @> '{"fileBytes":11,"imageBytes":0,"attachmentQuota":12,"clipboardItems":4}', 'dashboard uses exactly the same live attachment bytes as admission');
reset role;
update storage.buckets set file_size_limit=3 where id='workspace-clipboard';
set local role authenticated;
select is(workspace_prepare_clip(pg_temp.clip(8),pg_temp.files(8,array[4])),'too_large','bucket cap is honored before reserve or eviction');
set local request.jwt.claim.sub='b0000000-0000-4000-8000-000000000001';
select is(pg_temp.body(2),pg_temp.files(2,array[12]),'another account was not pruned');
select is(workspace_retired_images(),'[]'::jsonb,'cannot list another account’s retired objects');
set local request.jwt.claim.sub='a0000000-0000-4000-8000-000000000001';
select pg_temp.stage(10,pg_temp.files(10,array[1,1]),now()-interval '2 hours');
reset role;
update sync.clipboard_uploads set expires_at=now() where user_id=auth.uid() and id=pg_temp.clip(10);
set local role authenticated;
select is((select count(*) from storage.objects where split_part(name,'/',2)=pg_temp.clip(10) and workspace_retired_images() ? name),2::bigint,'both expired objects were listed for cleanup');
select is(workspace_prepare_clip(pg_temp.clip(10),pg_temp.files(10,array[1])),'ready','resume with only the first file');
select ok(not sync.clip_can_delete(name,created_at),'stale cleanup cannot delete a resumed transfer') from storage.objects where split_part(name,'/',2)=pg_temp.clip(10) and split_part(name,'/',3) like 'file-0-%';
select ok(pg_temp.edit(10,pg_temp.files(10,array[1]))->>0 is not null,'resumed transfer commits existing bytes');
select ok(not sync.clip_can_delete(name,created_at),'committed bytes are protected') from storage.objects where split_part(name,'/',2)=pg_temp.clip(10) and split_part(name,'/',3) like 'file-0-%';
select ok(sync.clip_can_delete(name,created_at),'discarded second file remains reclaimable even though the entry is live') from storage.objects where split_part(name,'/',2)=pg_temp.clip(10) and split_part(name,'/',3) like 'file-1-%';
select * from finish();
rollback;
