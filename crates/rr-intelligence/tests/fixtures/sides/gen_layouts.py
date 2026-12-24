# Makes the made-up layout_*.pdf files next to it: page layouts that were read wrongly.
import os
O=os.path.dirname(os.path.abspath(__file__))+'/layout_'
def pdf(name,pages,W=612,H=792):
    ob=[]; kids=[]
    n=4
    for rows in pages:
        s=''.join('BT /F1 %g Tf %g %g Td (%s) Tj ET\n'%(z,x,H-y,t.replace('\\','').replace('(','\\(').replace(')','\\)')) for x,y,t,z in rows)
        ob+=[(n,'<</Type/Page/Parent 2 0 R/MediaBox[0 0 %d %d]/Resources<</Font<</F1 3 0 R>>>>/Contents %d 0 R>>'%(W,H,n+1)),(n+1,'<</Length %d>>stream\n%s\nendstream'%(len(s),s))]; kids.append('%d 0 R'%n); n+=2
    ob=[(1,'<</Type/Catalog/Pages 2 0 R>>'),(2,'<</Type/Pages/Kids[%s]/Count %d>>'%(' '.join(kids),len(kids))),(3,'<</Type/Font/Subtype/Type1/BaseFont/Courier>>')]+ob
    o='%PDF-1.4\n'; off=[]
    for i,b in ob: off.append(len(o)); o+='%d 0 obj\n%s\nendobj\n'%(i,b)
    x=len(o); o+='xref\n0 %d\n0000000000 65535 f \n'%(len(ob)+1)+''.join('%010d 00000 n \n'%q for q in off)+'trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF'%(len(ob)+1,x)
    open(O+name+'.pdf','w').write(o)
A=lambda y,t:(108,y,t,12); C=lambda y,t:(252,y,t,12); L=lambda y,t:(180,y,t,12)
def H(y,n,t): return [(54,y,n,12),(108,y,t,12),(530,y,n,12)]
hd=[(54,47,'LOW TIDE EPISODE 108.',12)]
p1=hd+[A(95,'Mara ties the boat to the post and looks back at the house.'),C(119,'MARA'),L(131,'The rope is too short for this.'),A(155,'She throws the rest of it onto the wet planks of the dock.')]
p2=hd+[C(95,'JONAS'),L(107,'We are opening the gate at noon.'),A(131,'He walks up the hill with the lantern and does not turn.')]+H(179,'31','EXT. BEACH - NIGHT')+[A(203,'The fire has burned down to a few red coals in the sand.')]
pdf('1_opening_word',[p1+H(215,'30','INT. BOAT HOUSE - DAY')+[A(239,'Dust, nets, an old radio on the bench beside the window.')],p2])
pdf('2_same_number_twice',[hd+H(95,'12','INT. KITCHEN - DAY')+[A(119,'Mara fills the kettle and sets it down on the cold stove.')],hd+H(95,'14','EXT. ROAD - DAY')+[A(119,'A van goes past with one light out and its door half open.')]+H(215,'12','INT. SHED - NIGHT')+[A(239,'Jonas counts the oars twice and writes the number down.')]])
b=[A(119,'Mara fills the kettle and sets it down on the cold stove.'),C(143,'MARA'),L(155,'Tea first. Then the bad news.')]
pdf('3_heading_formats',[hd+H(95,'8.24','INT. KITCHEN - DAY')+b,hd+H(95,'A29','INT. CELLAR - DAY')+[A(119,'Jonas lifts the hatch and the smell of salt comes up at him.')]+H(215,'30','INT/EXT. VAN - NIGHT')+[A(239,'Rain on the roof. The wipers do not keep up with any of it.')]])
cs=[(36,30,'LOW TIDE  CALL SHEET  DAY 9 OF 40',9)]
for i in range(78): cs.append((36,50+i*9,'%d  INT. SET NUMBER %d - DAY'%(i+1,i) if i%6==0 else 'Unit item number %d for the crew to bring'%i,7)); cs.append((330,50+i*9,'7:%02dA  Person %d  see production office'%(i%60,i),7))
pdf('4_call_sheet_as_script',[cs,hd+H(95,'12','INT. KITCHEN - DAY')+b])
pg=hd+H(95,'45','INT. BARN - DAY')+[A(119,'Hay to the rafters. Mara climbs the ladder with the lamp.'),C(143,'JONAS'),L(155,'Mind the third step, it is loose.'),C(179,'MARA'),L(191,'No.'),A(215,'She goes on up and the light goes with her into the dark.')]
pdf('5_page_printed_twice',[pg,hd+H(95,'46','EXT. BARN - DAY')+[C(119,'JONAS'),L(131,'No.'),A(155,'Jonas waits below with both his hands around the ladder.')],pg])
lg=[(36,35,'LOW TIDE Episode 108 Shooting Script Sides For Day 9 Of 40 Unit A',12),(54,47,'Full Scene',12)]
pg6=[C(71,'MARA'),L(83,'You kept the lamp.'),C(107,'JONAS'),L(119,'It was mine.'),A(143,'He puts it on the table.'),C(167,'MARA'),L(179,'It was hers, and you knew it,'),L(191,'and you kept it.'),A(215,'A long silence between the two.')]
pdf('6_long_header_page_dropped',[lg+H(95,'12','INT. KITCHEN - DAY')+[A(119,'Mara fills the kettle and sets it down on the cold stove.')],lg+pg6])
pdf('7_centred_capitals_as_dual',[hd+H(95,'12','INT. KITCHEN - DAY')+[A(119,'Mara fills the kettle and sets it down on the cold stove.'),(155,143,'THE NEXT DAY',12),(300,143,'BACK AT SEA',12),A(160,'The boat.'),A(178,'Rain on the deck.'),A(196,'Wind.')]])
pdf('8_number_as_name',[hd+H(95,'12','INT. LAB - DAY')+[A(119,'The boy with the shaved head looks up from the grey table.'),C(143,'SEVEN'),L(155,'Who are you?'),C(179,'11'),L(191,'Nobody told me your name.'),C(215,'SEVEN'),L(227,'It is confidential, they said.')]])

def wide(name,inline):
    """Headings in a composite font whose widths are given as a range (`first last width`)."""
    h=lambda t:'<'+''.join('%04X'%ord(c) for c in t)+'>'
    rows=[(54,95,'12','F2'),(90,95,'INT. KITCHEN -','F2'),(196,95,'D12 -','F2'),(238,95,'DAY','F2'),(108,119,'Mara fills the kettle and sets it down on the cold stove.','F1'),(252,143,'MARA','F1'),(180,155,'Tea first. Then the bad news.','F1')]
    s=''.join('BT /%s 12 Tf %g %g Td %s Tj ET\n'%(f,x,792-y,h(t) if f=='F2' else '('+t+')') for x,y,t,f in rows)
    m='/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /U def /CMapType 2 def 1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfrange <0020> <007E> <0020> endbfrange endcmap end end'
    ob=['<</Type/Catalog/Pages 2 0 R>>','<</Type/Pages/Kids[3 0 R]/Count 1>>','<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 4 0 R/F2 5 0 R>>>>/Contents 10 0 R>>','<</Type/Font/Subtype/Type1/BaseFont/Courier>>','<</Type/Font/Subtype/Type0/BaseFont/Courier-Bold/Encoding/Identity-H/DescendantFonts[6 0 R]/ToUnicode 9 0 R>>','<</Type/Font/Subtype/CIDFontType2/BaseFont/Courier-Bold/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>/FontDescriptor 7 0 R/DW 1000/W 8 0 R>>','<</Type/FontDescriptor/FontName/Courier-Bold/Flags 4/FontBBox[0 -250 600 800]/ItalicAngle 0/Ascent 800/Descent -250/CapHeight 600/StemV 80>>','[32 126 600]','<</Length %d>>stream\n%s\nendstream'%(len(m),m),'<</Length %d>>stream\n%s\nendstream'%(len(s),s)]
    if inline: ob[4]=ob[4].replace('6 0 R',ob[5],1)
    o='%PDF-1.4\n'; off=[]
    for i,b in enumerate(ob): off.append(len(o)); o+='%d 0 obj\n%s\nendobj\n'%(i+1,b)
    x=len(o); o+='xref\n0 %d\n0000000000 65535 f \n'%(len(ob)+1)+''.join('%010d 00000 n \n'%q for q in off)+'trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF'%(len(ob)+1,x)
    open(O+name+'.pdf','w').write(o)
wide('11_width_as_range',False); wide('11_width_inside_font',True)
sch=[(36,40+i*24,'%d EXT. SET NUMBER %d - DAY'%(i+3,i),12) for i in range(12)]+[(36,52+i*24,'Some of them cross the yard there.',12) for i in range(12)]
pdf('10_list_of_scenes',[hd+H(95,'12','INT. KITCHEN - DAY')+b,sch])
