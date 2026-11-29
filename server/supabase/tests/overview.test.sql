begin;
create extension if not exists pgtap with schema extensions;
set local search_path = public, extensions;
select plan(18);

insert into auth.users(id) values ('10000000-0000-4000-8000-000000000001'), ('20000000-0000-4000-8000-000000000002');
insert into sync.users(id,display_name,revision) values ('10000000-0000-4000-8000-000000000001','not counted',1);
insert into sync.plugin_packages (plugin_id,version,sha256,size_bytes) values ('shared','1',repeat('f',64),128), ('other','2',repeat('b',64),256);
insert into sync.user_plugins(user_id,plugin_id,version,enabled,package_id,revision)
  select a.id,p.plugin_id,p.version,true,p.id,2 from auth.users a cross join sync.plugin_packages p
  where a.id='20000000-0000-4000-8000-000000000002' or (a.id='10000000-0000-4000-8000-000000000001' and p.plugin_id='shared');
insert into sync.clipboard_history(user_id,id,copied_at,pinned,image_hash,image_mime,image_size_bytes,image_width,image_height,revision)
  values ('10000000-0000-4000-8000-000000000001','clipboard-10000000-0000-4000-8000-000000000001',to_timestamp(1),false,repeat('a',64),'image/png',14,1,2,3);
insert into sync.clipboard_history(user_id,id,revision,deleted_at)
  values ('10000000-0000-4000-8000-000000000001','clipboard-10000000-0000-4000-8000-000000000002',4,now());
update storage.buckets set file_size_limit=8388608 where id='workspace-clipboard';
update storage.buckets set file_size_limit=33554432 where id='plugin-uploads';
select ok(not has_table_privilege('authenticated','sync.user_devices','select') and not has_table_privilege('authenticated','sync.user_devices','insert'), 'clients cannot bypass the account-scoped RPC');

set local role anon;
select throws_ok($$select workspace_overview('a0000000-0000-4000-8000-000000000001','One','Windows','1',true)$$,'42501',null,'signed out cannot list devices');
set local role authenticated;
select throws_ok($$select workspace_overview('a0000000-0000-4000-8000-000000000001','One','Windows','1',true)$$,'42501','Sign in required','role alone does not identify a user');
set local request.jwt.claim.sub='10000000-0000-4000-8000-000000000001';
select is(workspace_overview('b0000000-0000-4000-8000-000000000002','Two','macOS','1',false),null::jsonb,'background activity returns no dashboard');
select is(workspace_overview('a0000000-0000-4000-8000-000000000001','One','Windows','1',false),null::jsonb,'second device can report independently');
create temporary table a_view as select workspace_overview('a0000000-0000-4000-8000-000000000001','One','Windows','2',true) v;
select is(jsonb_array_length(v->'devices'),2,'repeated report does not duplicate a device') from a_view;
select ok(v#>'{devices,0}' @> '{"name":"One","version":"2","current":true,"platform":"Windows"}' and v#>'{devices,1}' @> '{"name":"Two","current":false}', 'current device first, metadata updated') from a_view;
select is((v#>>'{devices,0,lastSeenAt}')::bigint,(extract(epoch from now())*1000)::bigint,'activity timestamp is server time in milliseconds') from a_view;
select is((v->'usage')-'payloadBytes','{"attachmentQuota":1073741824,"fileBytes":0,"clipboardItems":1,"imageBytes":14,"packageBytes":128,"imageLimit":8388608,"packageLimit":33554432}'::jsonb,'live references only; limits reflect the stricter bucket') from a_view;
select is((v#>>'{usage,payloadBytes}')::integer,
  octet_length(jsonb_build_object('version','1','enabled',true,'sha256',repeat('f',64))::text) +
  octet_length(jsonb_build_object('text',null,'pinned',false,'copiedAt',1000,'image',jsonb_build_object('digest',repeat('a',64),'mime','image/png','bytes',14,'width',1,'height',2))::text),
  'payload counts live JSON bodies, not display names or tombstones') from a_view;

set local request.jwt.claim.sub='20000000-0000-4000-8000-000000000002';
create temporary table b_view as select workspace_overview('a0000000-0000-4000-8000-000000000001','Another account','Linux','1',true) v;
select is(jsonb_array_length(v->'devices'),1,'same device key cannot reveal the other account') from b_view;
select ok(v->'usage' @> '{"clipboardItems":0,"imageBytes":0,"packageBytes":384}', 'shared ZIP counted once for each owner, other private references not leaked') from b_view;
set local request.jwt.claim.sub='10000000-0000-4000-8000-000000000001';
select is(workspace_overview('b0000000-0000-4000-8000-000000000002','Two','macOS','1',true)#>>'{devices,1,name}','One','other account did not overwrite the original device');
select is((select array_agg(k) from jsonb_object_keys(workspace_overview('f0000000-0000-4000-8000-000000000001','Unregistered','Linux','1',true,'usage')) k),array['usage'],'quota refresh only returns usage');
select is(workspace_overview('a0000000-0000-4000-8000-000000000001','One','Windows','2',true,'devices'),jsonb_build_object('devices',(select v->'devices' from a_view)),'devices refresh does not compute usage; reading quota did not register a device');
select throws_ok($$select workspace_overview('a0000000-0000-4000-8000-000000000001','One','Windows','2',true,'typo')$$,'22023',null,'unknown overview section rejected');
select throws_ok($$select workspace_overview('a0000000-0000-4000-8000-000000000001',E'Bad\nname','Linux','1',false)$$,'23514',null,'reject control characters in device labels');
reset role;
delete from auth.users where id='10000000-0000-4000-8000-000000000001';
select is((select count(*) from sync.user_devices),1::bigint,'account deletion only removes its devices');
select * from finish();
rollback;
