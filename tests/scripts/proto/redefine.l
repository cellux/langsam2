(defprotocol Tag
  (tag [x]))

(extend-type Int Tag (tag [x] 1))
(def first-tag (tag 5))
(extend-type Int Tag (tag [x] 2))
(list first-tag (tag 5))
