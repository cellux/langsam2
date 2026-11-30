(def om (ordered-map :c 3 :a 1 :b 2))
(put! om :d 4)
(del! om :a)
(list (keys om) (vals om) (get om :c) (len om) (contains? om :a) (ordered-map? om))
