# Escritas antes de crear el vocabulario. No se ajusta Slicy mirando estas frases.
near=lambda a,b,e=1.2:abs(a-b)<e
NUEVAS=[
('déjame el muñeco con 9 centímetros de altura',lambda a,b:near(b['d'][0][2],90)),
('ponlo de espaldas',lambda a,b:b['m'][0]<-.8 or b['m'][5]<-.8),
('arrímalo dos centímetros a la derecha',lambda a,b:near(b['c'][0][0]-a['c'][0][0],20)),
('hazme un par de clones de esta figura',lambda a,b:b['n']==3),
('bórrame esto de la cama',lambda a,b:b['n']==0),
('a partir de ahora se llama Thor',lambda a,b:b['name'][0]=='Thor'),
('graba el número 7 en la base',lambda a,b:b['parts'][0]==2),
('dale un patrón de relleno de giroide',lambda a,b:b['p']['infillPattern']=='gyroid'),
('échale soportes con forma de árbol',lambda a,b:b['p']['support']!='none' and 'ree' in b['p'].get('supportStyle','')),
('quiero las paredes más gordas, que sean 5',lambda a,b:b['p']['wallLoops']==5),
('necesito meter un imán cuando vaya por 12 mm, que se detenga ahí',lambda a,b:len(b['ev'])==1 and near(b['ev'][0]['z'],12)),
('baja la temperatura de la cama a 55',lambda a,b:near(b['bed'],55,.1)),
]
