import sys, json, os, shutil, uuid
d=sys.argv[1]; media=os.path.join(os.path.dirname(os.path.abspath(__file__)),'media'); shutil.rmtree(d,ignore_errors=True)
for f in ('videos','voice','images'): os.makedirs(os.path.join(d,f))
v,a=uuid.uuid4().hex,uuid.uuid4().hex
shutil.copy(os.path.join(media,'v.mp4'),os.path.join(d,'videos',v+'.mp4')); shutil.copy(os.path.join(media,'a.wav'),os.path.join(d,'voice',a+'.wav'))
def note(h,t,x,y,w=355,hh=330,**k):
    n=dict(id=str(uuid.uuid4()),heading=h,text=t,x=x,y=y,width=w,height=hh,state='Visible'); n.update(k); return n
notes=[note('Shopping','☐ Milk\r\n☑ Bread {s}and butter{/s}\r\n☐ {s}Eggs{/s}',80,80,color='#FFF1A6',isImportant=True,mark='daisy'),
 note('ssourl.txt','{s}fsadfsdfasdfasdfsdf{/s}\r\n{s}**bold** and {red}red{/}{/s} normal',80,80,color='#D2E9FF',isImportant=True),
 note('','first line is the title of this tab\r\nmore',80,80,color='#FFD5E2'),
 note('Voice & video','Listen:\r\n![voice](voice/%s.wav)\r\n![video](videos/%s.mp4)\r\nend'%(a,v),500,80,460,520,color='#D4F2DA'),
 note('Dark one','![voice](voice/%s.wav)\r\nlight ink'%a,1000,80,color='#3B3F46'),
 note('Lonely','drop me',1000,450,color='#E7DDFF')]
json.dump(dict(version=2,notes=notes,focusSet=[],groups=[dict(notes=[n['id'] for n in notes[:3]],active=notes[1]['id'])]),open(os.path.join(d,'notes.json'),'w',encoding='utf-8'),ensure_ascii=False,indent=1)
json.dump(dict(uiLanguage=sys.argv[2] if len(sys.argv)>2 else 'vi',whatsNewSeen="tabs",allowAgents=True),open(os.path.join(d,'settings.json'),'w'))
